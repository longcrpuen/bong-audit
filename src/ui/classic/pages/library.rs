use std::collections::HashSet;

use bong::audio::AudioState;
use bong::models::{PlayHistoryEntry, Track};
use egui::{Align, CornerRadius, Frame, Id, Layout, Rect, RichText, Stroke, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SQUARE_CARD_GAP, TRACK_ROW_GAP, SmoothShelf, empty_box, render_clickable_track_row,
    render_shelf_header, render_square_track_card, render_track_rows_slice_draggable,
    show_vertical_scroll, square_card_size, visible_rows_range,
};
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::state::{LibrarySubTab, NavDestination, ViewsActions};

#[allow(clippy::too_many_arguments)]
pub fn render_library_view_with_drag(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    sub_tab: LibrarySubTab,
    liked_tracks: &[Track],
    liked_ids: &HashSet<u64>,
    history: &[PlayHistoryEntry],
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
    mut row_drag: Option<&mut Option<RowDrag>>,
    queue_drawer_open: bool,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Library.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Thư viện")
                            .font(theme.display(22.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(10.0);

                    for (tab, label) in [
                        (
                            LibrarySubTab::History,
                            format!("Lịch sử ({})", history.len()),
                        ),
                        (
                            LibrarySubTab::Liked,
                            format!("Đã thích ({})", liked_tracks.len()),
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
                        };
                        let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                        if !play_all_tracks.is_empty()
                            && icons::pill_icon_button(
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
                            actions.set_queue_and_play = Some((play_all_tracks, 0));
                        }
                        let (sec_fill, _, sec_fg) = theme.secondary_button();
                        if sub_tab == LibrarySubTab::History
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Làm mới")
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
                            empty_box(ui, theme, "Chưa có bài hát đã thích nào.");
                        } else {
                            let shelf_id = "lib_liked_highlights_shelf";
                            render_shelf_header(ui, theme, "Yêu thích nổi bật", shelf_id, true);
                            ui.add_space(8.0);
                            let highlights = &liked_tracks[..liked_tracks.len().min(10)];
                            let card_sz = square_card_size(ui.ctx(), theme);
                            let liked_hl_list_id = Id::new("bong_lib_liked_hl_drag");
                            SmoothShelf::new(shelf_id, theme)
                                .card_stride(card_sz.x + SQUARE_CARD_GAP)
                                .reset(reset_scroll)
                                .drag_scroll(!queue_drawer_open)
                                .show(ui, |ui| {
                                    let shelf_since = arrive::group(ui, "lib_liked_highlights");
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
                                                let (clicked, artist_clicked) =
                                                    render_square_track_card(
                                                        ui,
                                                        theme,
                                                        artwork,
                                                        ("lib_liked_card", track.id),
                                                        &track.title,
                                                        &track.artist,
                                                        track.artwork_url.as_deref(),
                                                        active_id == Some(track.id),
                                                        state.is_playing,
                                                    );
                                                ui.set_opacity(prev_op);
                                                if artist_clicked {
                                                    actions.open_artist_by_name = Some((
                                                        track.artist.clone(),
                                                        track.permalink_url.clone(),
                                                    ));
                                                } else if clicked {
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
                                RichText::new("Tất cả bài đã thích")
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
                        }
                    }
                    LibrarySubTab::History => {
                        if history.is_empty() {
                            empty_box(ui, theme, "Chưa có lịch sử nghe.");
                        } else {
                            let mut seen_ids = HashSet::new();
                            let deduped_highlights: Vec<&PlayHistoryEntry> = history
                                .iter()
                                .filter(|entry| seen_ids.insert(entry.track_id))
                                .take(10)
                                .collect();

                            let shelf_id = "lib_history_highlights_shelf";
                            render_shelf_header(ui, theme, "Nổi bật gần đây", shelf_id, true);
                            ui.add_space(8.0);
                            let card_sz = square_card_size(ui.ctx(), theme);
                            let hist_hl_list_id = Id::new("bong_lib_hist_hl_drag");
                            SmoothShelf::new(shelf_id, theme)
                                .card_stride(card_sz.x + SQUARE_CARD_GAP)
                                .reset(reset_scroll)
                                .drag_scroll(!queue_drawer_open)
                                .show(ui, |ui| {
                                    let shelf_since = arrive::group(ui, "lib_history_highlights");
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
                                                let (clicked, artist_clicked) =
                                                    render_square_track_card(
                                                        ui,
                                                        theme,
                                                        artwork,
                                                        ("lib_hist_card", entry.track_id),
                                                        &entry.title,
                                                        &entry.artist,
                                                        entry.artwork_url.as_deref(),
                                                        active_id == Some(entry.track_id),
                                                        state.is_playing,
                                                    );
                                                ui.set_opacity(prev_op);
                                                if artist_clicked {
                                                    actions.open_artist_by_name = Some((
                                                        entry.artist.clone(),
                                                        entry.permalink_url.clone(),
                                                    ));
                                                } else if clicked {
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
                                RichText::new("Lịch sử phát")
                                    .font(theme.display(18.0))
                                    .color(theme.on_surface),
                            );
                            ui.add_space(6.0);

                            ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                            let row_h = theme.classic.row_look.height;
                            let stride = row_h + TRACK_ROW_GAP;
                            let list_id = Id::new("bong_lib_history_drag");
                            let hist_since = arrive::group(ui, "lib_history");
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

                            for (idx, entry) in history.iter().enumerate().take(last).skip(first) {
                                arrive::item(ui, hist_since, idx, arrive::RISE, |ui| {
                                    let prev_op = ui.opacity();
                                    let entry_track = entry.to_track();
                                    if let Some(drag) = row_drag.as_deref_mut() {
                                        row_drag::grip(ui, drag, list_id, idx, &entry_track, row_h);
                                    }
                                    let is_active = active_id == Some(entry.track_id);
                                    let is_liked = liked_ids.contains(&entry.track_id);
                                    let outcome = render_clickable_track_row(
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
                                    );
                                    ui.set_opacity(prev_op);
                                    if outcome.artist_clicked {
                                        actions.open_artist_by_name =
                                            Some((entry.artist.clone(), entry.permalink_url.clone()));
                                    }
                                    if outcome.play_next_clicked {
                                        actions.play_next = Some(entry_track.clone());
                                    }
                                    if outcome.enqueue_clicked {
                                        actions.enqueue = Some(entry_track.clone());
                                    }
                                    if outcome.copy_url_clicked {
                                        actions.copy_url = Some(entry.permalink_url.clone());
                                    }
                                    if outcome.like_clicked {
                                        actions.toggle_like = Some(entry_track.clone());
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
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y, scroll_out.id)
}
