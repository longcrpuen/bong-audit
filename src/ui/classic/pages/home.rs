use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{MixedSelection, PlayHistoryEntry};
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
    SmoothShelf, apply_download_menu_action, apply_track_row_outcome, empty_box,
    frame_download_status, render_compact_track_tile, render_shelf_header,
    render_skeleton_square_card_shelf, render_skeleton_track_grid,
    render_square_track_card_with_download, show_vertical_scroll, square_card_size,
};
use crate::ui::color::unorm_ink;
use crate::ui::i18n::{AppLanguage, localize_soundcloud_shelf_title};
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
        false,
        theme.lang,
        reset_scroll,
        artwork,
        None,
        false,
    )
}

type IndexedSelection<'a> = (usize, &'a MixedSelection);

fn partition_mixed_selections<'a>(
    selections: &'a [MixedSelection],
    is_signed_in: bool,
) -> (
    Vec<IndexedSelection<'a>>,
    Vec<IndexedSelection<'a>>,
    Vec<IndexedSelection<'a>>,
) {
    let mut top_hero = Vec::new();
    let mut middle = Vec::new();
    let mut lower_recent = Vec::new();

    for (orig_idx, sel) in selections
        .iter()
        .filter(|s| !s.playlists.is_empty())
        .enumerate()
    {
        if is_signed_in {
            let trimmed = sel.title.trim();
            if trimmed.eq_ignore_ascii_case("more of what you like") {
                top_hero.push((orig_idx, sel));
            } else if trimmed.eq_ignore_ascii_case("recently played") {
                lower_recent.push((orig_idx, sel));
            } else {
                middle.push((orig_idx, sel));
            }
        } else {
            middle.push((orig_idx, sel));
        }
    }
    (top_hero, middle, lower_recent)
}

#[allow(clippy::too_many_arguments)]
fn render_mixed_selection_shelf(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    sel_idx: usize,
    sel: &MixedSelection,
    shelf_title_lang: AppLanguage,
    card_sz: egui::Vec2,
    reset_scroll: bool,
    queue_drawer_open: bool,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    let shelf_id = format!("home_mixed_shelf_{}_{}", sel_idx, sel.id);
    let display_title = localize_soundcloud_shelf_title(&sel.title, shelf_title_lang);
    render_shelf_header(ui, theme, &display_title, &shelf_id, true);
    if let Some(ref desc) = sel.description {
        if !desc.trim().is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(desc)
                        .font(theme.body_font(12.5))
                        .color(theme.on_surface_variant),
                )
                .truncate()
                .selectable(false),
            );
        }
    }
    ui.add_space(8.0);
    let mix_since = arrive::group(ui, ("home_mixed_items", sel_idx, &sel.id));
    SmoothShelf::new(&shelf_id, theme)
        .card_stride(card_sz.x + SQUARE_CARD_GAP)
        .reset(reset_scroll)
        .drag_scroll(!queue_drawer_open)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SQUARE_CARD_GAP;
                for (idx, pl) in sel.playlists.iter().enumerate() {
                    let card_rect = Rect::from_min_size(ui.cursor().min, card_sz);
                    if !ui.is_rect_visible(card_rect) {
                        ui.allocate_space(card_sz);
                        continue;
                    }
                    arrive::item(ui, mix_since, idx, arrive::RISE, |ui| {
                        let pl_out = render_playlist_card(
                            ui,
                            theme,
                            artwork,
                            ("home_mixed_pl", sel_idx, pl.id),
                            pl,
                        );
                        if pl_out.artist_clicked {
                            actions.open_artist_by_name =
                                Some((pl.creator.clone(), pl.permalink_url.clone()));
                        } else if pl_out.clicked {
                            actions.open_playlist_detail = Some(pl.clone());
                        }
                    });
                }
            });
        });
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
    is_signed_in: bool,
    shelf_title_lang: AppLanguage,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);
    let (top_hero_selections, middle_selections, lower_recent_selections) =
        partition_mixed_selections(&home_feed.mixed_selections, is_signed_in);
    let has_any_mixed = !top_hero_selections.is_empty()
        || !middle_selections.is_empty()
        || !lower_recent_selections.is_empty();

    let salt = NavDestination::Home.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(6.0);

                let card_sz = square_card_size(ui.ctx(), theme);
                let mut has_section_above = false;

                if is_signed_in {
                    // Authenticated top fold: place `More of what you like` FIRST at the very top.
                    for &(sel_idx, sel) in &top_hero_selections {
                        if has_section_above {
                            ui.add_space(SHELF_HEADING_GAP);
                        }
                        render_mixed_selection_shelf(
                            ui,
                            theme,
                            sel_idx,
                            sel,
                            shelf_title_lang,
                            card_sz,
                            reset_scroll,
                            queue_drawer_open,
                            artwork,
                            &mut actions,
                        );
                        has_section_above = true;
                    }
                } else {
                    let mut seen_ids = HashSet::new();
                    let deduped_recent: Vec<&PlayHistoryEntry> = history
                        .iter()
                        .filter(|entry| seen_ids.insert(entry.track_id))
                        .take(14)
                        .collect();

                    // Guest mode Section 1: local Recently Played
                    render_shelf_header(
                        ui,
                        theme,
                        theme.tr("Nghe gần đây", "Recently Played"),
                        "home_recent_shelf",
                        !deduped_recent.is_empty(),
                    );
                    ui.add_space(8.0);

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
                                        RichText::new(theme.tr(
                                            "Chưa có lịch sử nghe gần đây.",
                                            "No recent listening history yet.",
                                        ))
                                        .font(theme.body_font(13.5))
                                        .color(theme.on_surface_variant),
                                    );
                                    ui.add_space(10.0);
                                    let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                                    if icons::pill_icon_button(
                                        ui,
                                        theme,
                                        theme.tr("Khám phá tìm kiếm", "Explore & search"),
                                        13.0,
                                        cta_fill,
                                        cta_hover,
                                        cta_fg,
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
                        let recent_since = arrive::group(ui, "home_recent_shelf_items");
                        SmoothShelf::new("home_recent_shelf", theme)
                            .card_stride(card_sz.x + SQUARE_CARD_GAP)
                            .reset(reset_scroll)
                            .drag_scroll(!queue_drawer_open)
                            .show(ui, |ui| {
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
                                            let dl_status =
                                                frame_download_status(ui.ctx(), entry.track_id);
                                            let card_out = render_square_track_card_with_download(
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
                                                let entry_track = (*entry).to_track();
                                                apply_download_menu_action(
                                                    Some(dl_act),
                                                    &entry_track,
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
                            row_drag::carry(ui, drag, recent_list_id, theme, artwork);
                        }
                    }
                    has_section_above = true;
                }

                if has_section_above {
                    ui.add_space(SHELF_HEADING_GAP);
                }

                // Section 2: Quick Picks
                let quick_picks = &home_feed.quick_picks;
                ui.horizontal(|ui| {
                    ui.label(theme.heading_rich_text(theme.tr("Gợi ý nhanh", "Quick Picks")));
                    if !quick_picks.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                            if icons::pill_icon_button(
                                ui,
                                theme,
                                theme.tr("Phát tất cả", "Play all"),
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
                        theme.tr(
                            "Nghe một bài hát hoặc vào Khám phá để nhận gợi ý.",
                            "Play a track or visit Explore to get recommendations.",
                        ),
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

                // Section 3: Dynamic Mixed Selections shelves from /mixed-selections
                if home_feed.is_loading && !has_any_mixed {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(
                        ui,
                        theme,
                        theme.tr("Tuyển chọn & Mix", "Selections & Mixes"),
                        "home_mixed_shelf",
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
                } else {
                    for &(sel_idx, sel) in &middle_selections {
                        ui.add_space(SHELF_HEADING_GAP);
                        render_mixed_selection_shelf(
                            ui,
                            theme,
                            sel_idx,
                            sel,
                            shelf_title_lang,
                            card_sz,
                            reset_scroll,
                            queue_drawer_open,
                            artwork,
                            &mut actions,
                        );
                    }
                }

                // Section 4: More from Artists You Listen To
                let artist_picks = &home_feed.artist_picks;
                if home_feed.is_loading && artist_picks.is_empty() {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_shelf_header(
                        ui,
                        theme,
                        theme.tr("Từ nghệ sĩ bạn hay nghe", "More from Artists You Listen To"),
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
                        theme.tr("Từ nghệ sĩ bạn hay nghe", "More from Artists You Listen To"),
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
                    let ap_since = arrive::group(ui, "home_artist_picks_items");
                    SmoothShelf::new("home_artist_picks_shelf", theme)
                        .card_stride(card_sz.x + SQUARE_CARD_GAP)
                        .reset(reset_scroll)
                        .drag_scroll(!queue_drawer_open)
                        .show(ui, |ui| {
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
                                        let dl_status = frame_download_status(ui.ctx(), track.id);
                                        let card_out = render_square_track_card_with_download(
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
                                            actions.copy_url = Some(track.permalink_url.clone());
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

                // Authenticated lower fold: SoundCloud `Recently Played` moved lower down the page.
                for &(sel_idx, sel) in &lower_recent_selections {
                    ui.add_space(SHELF_HEADING_GAP);
                    render_mixed_selection_shelf(
                        ui,
                        theme,
                        sel_idx,
                        sel,
                        shelf_title_lang,
                        card_sz,
                        reset_scroll,
                        queue_drawer_open,
                        artwork,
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
            active_stream_preset: None,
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
                    system_urn: None,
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
                    AppLanguage::Vi,
                    false,
                    &mut artwork,
                    None,
                    false,
                );
            });
        });
    }

    #[test]
    fn home_has_no_duplicate_refresh_button_and_all_shelves_share_card_metrics_across_all_presets()
    {
        use bong::models::{MixedSelection, PlaylistSummary};
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
        use crate::ui::classic::widgets::square_card_metrics;
        use crate::ui::classic::pages::test_support::{sample_audio_state, sample_track};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<Track> = (1..=4_u64)
            .map(|i| sample_track(i, &format!("Quick Track {i}"), &format!("Artist {i}")))
            .collect();
        let artist_pick_tracks: Vec<Track> = (1..=4_u64)
            .map(|i| sample_track(50 + i, &format!("Artist Pick {i}"), &format!("Pick Artist {i}")))
            .collect();
        let history = vec![PlayHistoryEntry {
            id: 1,
            track_id: 1,
            title: "Recent 1".into(),
            artist: "Recent Artist".into(),
            duration_ms: 180_000,
            permalink_url: "https://soundcloud.com/recent/1".into(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 1_700_000_000,
        }];
        let state = sample_audio_state(Some(tracks[0].clone()));
        let liked = HashSet::new();

        for preset in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let theme = BongTheme::from_appearance(
                    &AppearanceConfig {
                        preset,
                        theme_mode: mode,
                        ..Default::default()
                    },
                    None,
                    Color32::WHITE,
                    mode == ThemeMode::Light,
                );
                for is_loading in [false, true] {
                    let feed = HomeFeedState {
                        quick_picks: tracks.clone(),
                        mixed_selections: vec![
                            MixedSelection {
                                id: "trending-by-genre".into(),
                                title: "Trending by genre".into(),
                                description: None,
                                playlists: vec![PlaylistSummary {
                                    id: 91,
                                    system_urn: Some("soundcloud:system-playlists:trending-by-genre:trap".into()),
                                    title: "Trap".into(),
                                    creator: "Curator One".into(),
                                    artwork_url: None,
                                    permalink_url: "https://soundcloud.com/curator-one/sets/trap".into(),
                                    track_count: 50,
                                    is_album: false,
                                }],
                            },
                            MixedSelection {
                                id: "made-for-you".into(),
                                title: "Made for you".into(),
                                description: Some("Personalized mixes".into()),
                                playlists: vec![PlaylistSummary {
                                    id: 92,
                                    system_urn: None,
                                    title: "Daily Mix 1".into(),
                                    creator: "DJ Mix".into(),
                                    artwork_url: None,
                                    permalink_url: "https://soundcloud.com/dj-mix/sets/daily".into(),
                                    track_count: 20,
                                    is_album: false,
                                }],
                            },
                        ],
                        artist_picks: artist_pick_tracks.clone(),
                        artist_pick_names: vec!["Pick Artist 1".into()],
                        is_loading,
                        ..Default::default()
                    };

                    let ctx = egui::Context::default();
                    configure_vietnamese_fonts(&ctx);
                    let mut out = egui::FullOutput::default();
                    for t in [0.0_f64, 1.5] {
                        out = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1400.0))),
                                time: Some(t),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::CentralPanel::default().show(ctx, |ui| {
                                    let _ = render_home_view_with_drag(
                                        ui,
                                        &theme,
                                        &state,
                                        &liked,
                                        &history,
                                        false,
                                        &feed,
                                        false,
                                        AppLanguage::Vi,
                                        false,
                                        &mut artwork,
                                        None,
                                        false,
                                    );
                                });
                            },
                        );
                    }
                    let m = square_card_metrics(&ctx, &theme);

                    let has_dup_refresh = out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Text(t) => {
                            let s = t.galley.job.text.as_str();
                            s == "Làm mới" || s == "Đang tải..."
                        }
                        _ => false,
                    });
                    assert!(
                        !has_dup_refresh,
                        "Home ({preset:?}, {mode:?}, loading={is_loading}) must NOT render duplicate refresh button"
                    );

                    // Both dynamic /mixed-selections shelves render with localized Vietnamese titles by default.
                    let texts: Vec<&str> = out
                        .shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                            _ => None,
                        })
                        .collect();
                    assert!(texts.contains(&"Thịnh hành theo thể loại"));
                    assert!(texts.contains(&"Dành riêng cho bạn"));

                    // Verify identical card art dimensions (144x144) across Recent, Mixed, and Artist Picks cards.
                    let recent_pos = out
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == "Recent 1" => Some(t.pos),
                            _ => None,
                        })
                        .expect("Recent 1 text");
                    let trap_pos = out
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == "Trap" => Some(t.pos),
                            _ => None,
                        })
                        .expect("Trap text");
                    let artist_pick_pos = out
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == "Artist Pick 1" => {
                                Some(t.pos)
                            }
                            _ => None,
                        })
                        .expect("Artist Pick 1 text");
                    assert!(
                        (recent_pos.x - trap_pos.x).abs() < 1.0
                            && (recent_pos.x - artist_pick_pos.x).abs() < 1.0,
                        "All horizontal shelf first cards must align with identical square_card_metrics padding ({preset:?}, {mode:?}): recent={}, trap={}, pick={}",
                        recent_pos.x,
                        trap_pos.x,
                        artist_pick_pos.x
                    );
                    assert_eq!(m.img_size, 144.0);
                }
            }
        }
    }

    #[test]
    fn home_horizontal_shelf_artist_subtitles_trigger_artist_navigation_across_all_presets() {
        use bong::models::{MixedSelection, PlaylistSummary};
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
        use crate::ui::classic::pages::test_support::{sample_audio_state, sample_track};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = vec![sample_track(201, "Pick Title", "Pick Artist")];
        let history = vec![PlayHistoryEntry {
            id: 1,
            track_id: 101,
            title: "Recent Title".into(),
            artist: "Recent Artist".into(),
            duration_ms: 180_000,
            permalink_url: "https://soundcloud.com/recent-artist/recent-title".into(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 1_700_000_000,
        }];
        let feed = HomeFeedState {
            quick_picks: Vec::new(),
            mixed_selections: vec![MixedSelection {
                id: "mix".into(),
                title: "Trending Mixes".into(),
                description: None,
                playlists: vec![PlaylistSummary {
                    id: 301,
                    system_urn: None,
                    title: "Curated Set".into(),
                    creator: "Mix Curator".into(),
                    artwork_url: None,
                    permalink_url: "https://soundcloud.com/mix-curator/sets/curated".into(),
                    track_count: 10,
                    is_album: false,
                }],
            }],
            artist_picks: tracks.clone(),
            artist_pick_names: vec!["Pick Artist".into(), "Other Artist".into()],
            ..Default::default()
        };
        let state = sample_audio_state(None);
        let liked = HashSet::new();

        for preset in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let theme = BongTheme::from_appearance(
                    &AppearanceConfig {
                        preset,
                        theme_mode: mode,
                        ..Default::default()
                    },
                    None,
                    Color32::WHITE,
                    mode == ThemeMode::Light,
                );
                let ctx = egui::Context::default();
                configure_vietnamese_fonts(&ctx);
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1400.0));

                let mut render_step = |time: f64, events: Vec<egui::Event>| {
                    let mut captured = ViewsActions::default();
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            time: Some(time),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let (actions, _, _) = render_home_view_with_drag(
                                    ui,
                                    &theme,
                                    &state,
                                    &liked,
                                    &history,
                                    false,
                                    &feed,
                                    false,
                                    AppLanguage::Vi,
                                    false,
                                    &mut artwork,
                                    None,
                                    false,
                                );
                                captured = actions;
                            });
                        },
                    );
                    (out, captured)
                };

                let (_settled0, _) = render_step(0.0, Vec::new());
                let (_settled15, _) = render_step(1.5, Vec::new());
                let (settled, _) = render_step(2.0, Vec::new());

                let text_center = |label: &str| -> Pos2 {
                    settled
                        .shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            egui::Shape::Text(t) if t.galley.job.text == label => {
                                Some(t.pos + t.galley.size() * 0.5)
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("missing text {label} ({preset:?}, {mode:?})"))
                };

                for (idx, (artist_label, expected_name)) in [
                    ("Recent Artist", "Recent Artist"),
                    ("Mix Curator", "Mix Curator"),
                    ("Pick Artist", "Pick Artist"),
                ]
                .into_iter()
                .enumerate()
                {
                    let pt = text_center(artist_label);
                    let t_base = 2.2 + idx as f64 * 0.2;
                    let _ = render_step(t_base, vec![egui::Event::PointerMoved(pt)]);
                    let _ = render_step(
                        t_base + 0.01,
                        vec![egui::Event::PointerButton {
                            pos: pt,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                    let (_, act) = render_step(
                        t_base + 0.02,
                        vec![egui::Event::PointerButton {
                            pos: pt,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                    assert_eq!(
                        act.open_artist_by_name.as_ref().map(|(n, _)| n.as_str()),
                        Some(expected_name),
                        "clicking '{artist_label}' at {pt:?} ({preset:?}, {mode:?}) must open Artist page; play_hist={}, open_pl={}, play_q={}",
                        act.play_history_entry.is_some(),
                        act.open_playlist_detail.is_some(),
                        act.set_queue_and_play.is_some(),
                    );
                    assert!(act.play_history_entry.is_none());
                    assert!(act.open_playlist_detail.is_none());
                    assert!(act.set_queue_and_play.is_none());
                }

                // Clicking the playlist title opens Playlist detail (not Artist).
                let pl_title_pt = text_center("Curated Set");
                let _ = render_step(
                    3.0,
                    vec![
                        egui::Event::PointerMoved(pl_title_pt),
                        egui::Event::PointerButton {
                            pos: pl_title_pt,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, pl_act) = render_step(
                    3.02,
                    vec![egui::Event::PointerButton {
                        pos: pl_title_pt,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
                assert!(pl_act.open_playlist_detail.is_some());
                assert!(pl_act.open_artist_by_name.is_none());
            }
        }
    }

    #[test]
    fn home_lower_dynamic_shelves_scroll_via_drag_shift_wheel_and_steppers() {
        use bong::models::{MixedSelection, PlaylistSummary};
        use crate::ui::classic::pages::test_support::{sample_audio_state, sample_track};
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
        use crate::ui::classic::shelf::{begin_frame, shelf_is_overflowing, shelf_scroll_offset_and_id};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let history: Vec<PlayHistoryEntry> = (1..=12_u64)
            .map(|i| PlayHistoryEntry {
                id: i as i64,
                track_id: 100 + i,
                title: format!("Recent Track {i}"),
                artist: format!("Recent Artist {i}"),
                duration_ms: 180_000,
                permalink_url: format!("https://soundcloud.com/recent/track-{i}"),
                artwork_url: None,
                waveform_url: None,
                transcodings: Vec::new(),
                played_at: 1_700_000_000 + i as i64,
            })
            .collect();

        let quick_picks: Vec<Track> = (1..=12_u64)
            .map(|i| sample_track(200 + i, &format!("Quick Pick {i}"), &format!("QP Artist {i}")))
            .collect();

        let make_playlists = |base_id: u64, prefix: &str| -> Vec<PlaylistSummary> {
            (1..=12_u64)
                .map(|i| PlaylistSummary {
                    id: base_id + i,
                    system_urn: None,
                    title: format!("{prefix} Mix {i}"),
                    creator: format!("{prefix} Creator {i}"),
                    artwork_url: None,
                    permalink_url: format!("https://soundcloud.com/curator/sets/{prefix}-{i}"),
                    track_count: 15,
                    is_album: false,
                })
                .collect()
        };

        let mixed_selections = vec![
            MixedSelection {
                id: "sel_alpha".into(),
                title: "Tuyển chọn & Mix Alpha".into(),
                description: Some("Mô tả tuyển chọn Alpha".into()),
                playlists: make_playlists(1000, "Alpha"),
            },
            MixedSelection {
                id: "sel_beta".into(),
                title: "Tuyển chọn & Mix Beta".into(),
                description: None,
                playlists: make_playlists(2000, "Beta"),
            },
        ];

        let artist_picks: Vec<Track> = (1..=12_u64)
            .map(|i| sample_track(3000 + i, &format!("Artist Pick {i}"), &format!("Fav Artist {i}")))
            .collect();

        let feed = HomeFeedState {
            quick_picks,
            mixed_selections,
            artist_picks,
            artist_pick_names: vec!["Fav Artist 1".into(), "Fav Artist 2".into()],
            ..Default::default()
        };
        let state = sample_audio_state(None);
        let liked = HashSet::new();
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::default(),
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));

        let mut render_frame = |time: f64, events: Vec<egui::Event>| -> (egui::FullOutput, f32, Id) {
            let mut scroll_y = 0.0_f32;
            let mut scroll_id = Id::NULL;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_actions, sy, sid) = render_home_view_with_drag(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &history,
                            false,
                            &feed,
                            false,
                            AppLanguage::Vi,
                            false,
                            &mut artwork,
                            None,
                            false,
                        );
                        scroll_y = sy;
                        scroll_id = sid;
                    });
                },
            );
            (out, scroll_y, scroll_id)
        };

        // Prime frames at scroll_y = 0
        let (_, _, vscroll_id) = render_frame(0.0, Vec::new());
        let _ = render_frame(0.016, Vec::new());

        let dyn_shelf_0 = "home_mixed_shelf_0_sel_alpha";
        let dyn_shelf_1 = "home_mixed_shelf_1_sel_beta";
        let ap_shelf = "home_artist_picks_shelf";

        // Scroll vertically down so dyn_shelf_0 is comfortably inside the 720px viewport.
        let mut st = egui::scroll_area::State::load(&ctx, vscroll_id).unwrap_or_default();
        st.offset.y = 520.0;
        st.store(&ctx, vscroll_id);
        let _ = render_frame(0.032, Vec::new());
        let _ = render_frame(0.048, Vec::new());

        let shelf_state = |sid: &str| {
            let key = Id::new(("bong_smooth_shelf_state", sid));
            ctx.data(|d| d.get_temp::<crate::ui::classic::shelf::SmoothShelfState>(key))
                .unwrap_or_else(|| panic!("missing SmoothShelfState for {sid}"))
        };

        let card_sz = square_card_size(&ctx, &theme);
        let s_recent = shelf_state("home_recent_shelf");
        let s_dyn0 = shelf_state(dyn_shelf_0);
        let s_dyn1 = shelf_state(dyn_shelf_1);
        let s_ap = shelf_state(ap_shelf);

        assert!(shelf_is_overflowing(&ctx, dyn_shelf_0), "dyn_shelf_0 must overflow 1280px");
        assert!(shelf_is_overflowing(&ctx, dyn_shelf_1), "dyn_shelf_1 must overflow 1280px");
        assert!(shelf_is_overflowing(&ctx, ap_shelf), "artist_picks shelf must overflow 1280px");

        // Top shelf must not bloat vertically beyond its card row, and lower shelves must not collapse to 0px height.
        let rect_recent = s_recent.last_rect.expect("recent last_rect");
        assert!(
            rect_recent.height() <= card_sz.y + 8.0,
            "top shelf last_rect must match content height (~{}), got {}",
            card_sz.y,
            rect_recent.height()
        );
        let rect0 = s_dyn0.last_rect.expect("dyn_shelf_0 last_rect");
        assert!(
            rect0.height() >= card_sz.y - 2.0,
            "lower dynamic shelf last_rect must have full card height (~{}), got {}",
            card_sz.y,
            rect0.height()
        );
        let rect_ap0 = s_ap.last_rect.expect("artist_picks last_rect");
        assert!(
            rect_ap0.height() >= card_sz.y - 2.0,
            "artist_picks shelf last_rect must have full card height (~{}), got {}",
            card_sz.y,
            rect_ap0.height()
        );
        let _ = s_dyn1;

        // (a) Simulate horizontal pointer drag on the card body of lower dynamic shelf 0
        let drag_start = Pos2::new(rect0.center().x + 120.0, rect0.min.y + card_sz.y * 0.5);
        let mut t = 0.064;
        let _ = render_frame(
            t,
            vec![
                egui::Event::PointerMoved(drag_start),
                egui::Event::PointerButton {
                    pos: drag_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let mut px = drag_start.x;
        for _ in 0..8 {
            t += 0.016;
            px -= 24.0;
            let _ = render_frame(t, vec![egui::Event::PointerMoved(Pos2::new(px, drag_start.y))]);
        }
        t += 0.016;
        let _ = render_frame(
            t,
            vec![egui::Event::PointerButton {
                pos: Pos2::new(px, drag_start.y),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        t += 0.016;
        let _ = render_frame(t, Vec::new());
        let x_after_drag = shelf_scroll_offset_and_id(&ctx, dyn_shelf_0).0;
        assert!(
            x_after_drag > 0.0,
            "horizontal pointer drag on lower dynamic shelf must advance offset, got {x_after_drag}"
        );

        // (b) Simulate Shift + MouseWheel over lower dynamic shelf 1
        let mut st = egui::scroll_area::State::load(&ctx, vscroll_id).unwrap_or_default();
        st.offset.y = 840.0;
        st.store(&ctx, vscroll_id);
        t += 0.016;
        let _ = render_frame(t, Vec::new());
        t += 0.016;
        let (out_dyn1, _, _) = render_frame(t, Vec::new());
        let s_dyn1 = shelf_state(dyn_shelf_1);
        let rect1 = s_dyn1.last_rect.expect("dyn_shelf_1 last_rect");
        let wheel_pt = Pos2::new(rect1.center().x, rect1.min.y + card_sz.y * 0.5);

        t += 0.016;
        let _ = render_frame(
            t,
            vec![
                egui::Event::PointerMoved(wheel_pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -140.0),
                    modifiers: egui::Modifiers::SHIFT,
                },
            ],
        );
        for _ in 0..4 {
            t += 0.016;
            let _ = render_frame(t, Vec::new());
        }
        let x_after_wheel = shelf_scroll_offset_and_id(&ctx, dyn_shelf_1).0;
        assert!(
            x_after_wheel > 0.0,
            "Shift+MouseWheel on lower dynamic shelf must advance offset, got {x_after_wheel}"
        );

        // (c) Clicking < > stepper arrows on lower dynamic shelf 1 advances and retreats offset cleanly.
        // Locate the header row Y from the shelf title text, and the two 30x30 right-aligned steppers.
        let header_y = out_dyn1
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Tuyển chọn & Mix Beta" => {
                    Some(t.pos.y + t.galley.size().y * 0.5)
                }
                _ => None,
            })
            .expect("dyn_shelf_1 header title must be visible");
        let right_arrow = Pos2::new(rect1.right() - 15.0, header_y);
        let left_arrow = Pos2::new(rect1.right() - 51.0, header_y);

        let mut click_at = |pt: Pos2| {
            t += 0.016;
            let _ = render_frame(
                t,
                vec![
                    egui::Event::PointerMoved(pt),
                    egui::Event::PointerButton {
                        pos: pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            t += 0.016;
            let _ = render_frame(
                t,
                vec![egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            for _ in 0..20 {
                t += 0.016;
                let _ = render_frame(t, Vec::new());
            }
        };

        let x_before_right = shelf_scroll_offset_and_id(&ctx, dyn_shelf_1).0;
        click_at(right_arrow);
        let x_after_right = shelf_scroll_offset_and_id(&ctx, dyn_shelf_1).0;
        assert!(
            x_after_right > x_before_right + 50.0,
            "clicking > stepper must advance shelf offset ({x_before_right} -> {x_after_right})"
        );
        click_at(left_arrow);
        let x_after_left = shelf_scroll_offset_and_id(&ctx, dyn_shelf_1).0;
        assert!(
            x_after_left < x_after_right - 50.0,
            "clicking < stepper must retreat shelf offset ({x_after_right} -> {x_after_left})"
        );

        // Also verify `Từ nghệ sĩ bạn hay nghe` (artist_picks_shelf) scrolls via drag & Shift+Wheel.
        let mut st = egui::scroll_area::State::load(&ctx, vscroll_id).unwrap_or_default();
        st.offset.y = 1120.0;
        st.store(&ctx, vscroll_id);
        t += 0.016;
        let _ = render_frame(t, Vec::new());
        t += 0.016;
        let _ = render_frame(t, Vec::new());
        let rect_ap = shelf_state(ap_shelf).last_rect.expect("ap last_rect");
        let ap_pt = Pos2::new(rect_ap.center().x, rect_ap.min.y + card_sz.y * 0.5);
        t += 0.016;
        let _ = render_frame(
            t,
            vec![
                egui::Event::PointerMoved(ap_pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -140.0),
                    modifiers: egui::Modifiers::SHIFT,
                },
            ],
        );
        for _ in 0..4 {
            t += 0.016;
            let _ = render_frame(t, Vec::new());
        }
        let ap_x = shelf_scroll_offset_and_id(&ctx, ap_shelf).0;
        assert!(
            ap_x > 0.0,
            "Shift+MouseWheel on artist_picks shelf must advance offset, got {ap_x}"
        );
    }

    #[test]
    fn authenticated_home_hides_local_recent_reorders_shelves_and_respects_vi_en_language() {
        use bong::models::{MixedSelection, PlaylistSummary};
        use crate::ui::classic::pages::test_support::{sample_audio_state, sample_track};
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let make_pl = |id: u64, title: &str| PlaylistSummary {
            id,
            system_urn: None,
            title: title.into(),
            creator: "SoundCloud".into(),
            artwork_url: None,
            permalink_url: format!("https://soundcloud.com/sc/sets/{id}"),
            track_count: 10,
            is_album: false,
        };
        let history = vec![PlayHistoryEntry {
            id: 1,
            track_id: 999,
            title: "Local History Track Only".into(),
            artist: "Local Artist".into(),
            duration_ms: 180_000,
            permalink_url: "https://soundcloud.com/local/999".into(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 1_700_000_000,
        }];
        let feed = HomeFeedState {
            quick_picks: vec![sample_track(1, "Quick Track", "QP Artist")],
            mixed_selections: vec![
                MixedSelection {
                    id: "recent".into(),
                    title: "Recently Played".into(),
                    description: None,
                    playlists: vec![make_pl(10, "SC Recent Set")],
                },
                MixedSelection {
                    id: "albums".into(),
                    title: "Albums for you".into(),
                    description: None,
                    playlists: vec![make_pl(11, "Album Pick")],
                },
                MixedSelection {
                    id: "more".into(),
                    title: "More of what you like".into(),
                    description: None,
                    playlists: vec![make_pl(12, "Hero Mix")],
                },
                MixedSelection {
                    id: "mixed".into(),
                    title: "Mixed for Minh".into(),
                    description: None,
                    playlists: vec![make_pl(13, "Minh Mix")],
                },
            ],
            artist_picks: vec![sample_track(2, "Artist Pick Track", "Fav Artist")],
            artist_pick_names: vec!["Fav Artist".into()],
            ..Default::default()
        };
        let state = sample_audio_state(None);
        let liked = HashSet::new();
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );

        let run_home = |is_signed_in: bool, lang: AppLanguage, art: &mut ArtworkCache| {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 2600.0));
            let mut out = egui::FullOutput::default();
            for t in [0.0_f64, 1.5] {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_home_view_with_drag(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &history,
                                false,
                                &feed,
                                is_signed_in,
                                lang,
                                false,
                                art,
                                None,
                                false,
                            );
                        });
                    },
                );
            }
            out
        };

        let find_y = |out: &egui::FullOutput, label: &str| -> Option<f32> {
            out.shapes.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos.y),
                _ => None,
            })
        };
        let count_label = |out: &egui::FullOutput, label: &str| -> usize {
            out.shapes
                .iter()
                .filter(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.job.text == label))
                .count()
        };

        // 1. Signed-in + Vi (default): local recent hidden, no duplicate "Nghe gần đây", strict order.
        let vi_signed_in = run_home(true, AppLanguage::Vi, &mut artwork);
        assert!(
            find_y(&vi_signed_in, "Local History Track Only").is_none(),
            "signed-in Home must hide local recent history shelf"
        );
        assert_eq!(
            count_label(&vi_signed_in, "Nghe gần đây"),
            1,
            "signed-in Home must show exactly one 'Nghe gần đây' (from SoundCloud)"
        );
        let y_hero = find_y(&vi_signed_in, "Có thể bạn sẽ thích").expect("hero Vi heading");
        let y_qp = find_y(&vi_signed_in, "Gợi ý nhanh").expect("Quick Picks heading");
        let y_albums = find_y(&vi_signed_in, "Album dành cho bạn").expect("Albums Vi heading");
        let y_mixed = find_y(&vi_signed_in, "Mix dành cho Minh").expect("Mixed Vi heading");
        let y_artist = find_y(&vi_signed_in, "Từ nghệ sĩ bạn hay nghe").expect("Artist Picks");
        let y_recent = find_y(&vi_signed_in, "Nghe gần đây").expect("SC Recently Played Vi");
        assert!(
            y_hero < y_qp && y_qp < y_albums && y_albums < y_mixed && y_mixed < y_artist && y_artist < y_recent,
            "expected order hero < qp < albums < mixed < artist < recent; got {y_hero}, {y_qp}, {y_albums}, {y_mixed}, {y_artist}, {y_recent}"
        );

        // 2. Signed-in + En: original English SoundCloud shelf titles in the same clean order.
        let en_signed_in = run_home(true, AppLanguage::En, &mut artwork);
        assert!(find_y(&en_signed_in, "Local History Track Only").is_none());
        let y_en_hero = find_y(&en_signed_in, "More of what you like").expect("hero En");
        let y_en_qp = find_y(&en_signed_in, "Gợi ý nhanh").expect("qp");
        let y_en_albums = find_y(&en_signed_in, "Albums for you").expect("albums En");
        let y_en_mixed = find_y(&en_signed_in, "Mixed for Minh").expect("mixed En");
        let y_en_recent = find_y(&en_signed_in, "Recently Played").expect("recent En");
        assert!(
            y_en_hero < y_en_qp && y_en_qp < y_en_albums && y_en_albums < y_en_mixed && y_en_mixed < y_en_recent
        );

        // 3. Guest mode (signed out): local `Nghe gần đây` shelf remains visible at top.
        let guest_out = run_home(false, AppLanguage::Vi, &mut artwork);
        assert!(
            find_y(&guest_out, "Local History Track Only").is_some(),
            "guest Home must keep local recent history shelf"
        );
        let y_local_recent = find_y(&guest_out, "Nghe gần đây").expect("local recent");
        let y_guest_qp = find_y(&guest_out, "Gợi ý nhanh").expect("guest qp");
        assert!(y_local_recent < y_guest_qp);
    }
}
