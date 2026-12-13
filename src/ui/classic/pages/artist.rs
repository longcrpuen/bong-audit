use std::collections::HashSet;

use bong::audio::AudioState;
use egui::{Align, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, UiBuilder, pos2, vec2};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    empty_box, format_compact_count, paint_avatar, render_error_banner, render_skeleton_track_rows,
    render_track_rows_slice, reset_vertical_scroll_state,
};
use crate::ui::state::{ArtistPageState, NavDestination, ViewsActions};

#[allow(clippy::too_many_arguments)]
pub fn render_artist_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    artist_page: &ArtistPageState,
    liked_ids: &HashSet<u64>,
    reset_scroll: bool,
    artwork: &mut ArtworkCache,
) -> (ViewsActions, f32, Id) {
    let mut actions = ViewsActions::default();
    let active_id = state.active_track.as_ref().map(|t| t.id);

    let salt = NavDestination::Artist.scroll_id_salt();
    if reset_scroll {
        reset_vertical_scroll_state(ui, salt);
    }

    let mut scroll = egui::ScrollArea::vertical().scroll_bar_rect(crate::ui::classic::widgets::scrollbar_rect_below_notch(ui))
        .id_salt(salt)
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
                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(row_w, 96.0), Sense::empty());
                            let has_play_all = !artist_page.tracks.is_empty();
                            let right_reserve = if has_play_all { 132.0 } else { 0.0 };

                            let avatar_slot = Rect::from_min_size(row_rect.min, vec2(96.0, 96.0));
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
                            let text_rect = Rect::from_min_max(
                                pos2(text_left, text_top),
                                pos2(text_right, text_top + stack_h),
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
                                        RichText::new("NGHỆ SĨ")
                                            .font(theme.mono(10.5))
                                            .color(strap_col),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&artist.username)
                                                .font(theme.display(22.0))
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
                        .font(theme.display(18.0))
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

    (actions, scroll_out.state.offset.y, scroll_out.id)
}
