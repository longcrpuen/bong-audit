//! Stationary Explore filters and discovery content.

use bong::config::{AppLanguage, M3eMotionPreset};
use bong::models::{ChartKind, EXPLORE_GENRES, EXPLORE_VIBES, Track};
use egui::{
    Align, Align2, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText, Sense, Ui,
    UiBuilder, pos2, vec2,
};

use crate::ui::classic::shelf::SmoothShelf;
use crate::ui::classic::{ClassicFrameInput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::state::{ViewsActions, format_duration_ms};

use super::color::M3ePalette;
use super::controls::{
    self, DynamicButtonGroupState, font_mono_bold, m3e_connected_button_group, m3e_filter_chips,
    m3e_pill_action_button, m3e_state_layer_alpha,
};
use super::focus::m3e_drag_theme;
use super::home_view::render_m3e_shelf_header;
use super::shell::{
    DiscoveryTrackTile, DiscoveryTrackUi, font_body, font_display, font_display_round,
    font_semibold, m3e_page_content_margin, m3e_page_scroll, paint_shelf_label, paint_simple_thumb,
    render_m3e_track_context_menu, render_two_column_track_skeleton, split_two_column_row,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_explore_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    motion: M3eMotionPreset,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    kind_group: &mut DynamicButtonGroupState,
    genre_group: &mut DynamicButtonGroupState,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    m3e_page_scroll(
        ui,
        "m3e_explore_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
            m3e_page_content_margin(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;

                // Keep top filter header & genre chips 100% stationary during partial loading/switching.
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let kind_opts = [
                            (ChartKind::Top, i18n::chart_kind_label(lang, ChartKind::Top)),
                            (
                                ChartKind::Trending,
                                i18n::chart_kind_label(lang, ChartKind::Trending),
                            ),
                        ];
                        let (picked_kind, kind_rep) = m3e_connected_button_group(
                            ui,
                            "m3e_explore_kind_group",
                            &kind_opts,
                            input.explore_state.kind,
                            40.0,
                            palette,
                            motion,
                            kind_group,
                        );
                        needs_repaint |= kind_rep;
                        if let Some(kind) = picked_kind {
                            actions.select_explore_kind = Some(kind);
                        }

                        ui.add_space(10.0);
                        let genre_opts: [(&str, &str); EXPLORE_GENRES.len()] =
                            std::array::from_fn(|i| {
                                let genre = &EXPLORE_GENRES[i];
                                (genre.id, i18n::explore_genre_label(lang, genre))
                            });
                        let (picked_genre, genre_rep) = m3e_filter_chips(
                            ui,
                            "m3e_explore_genre_group",
                            &genre_opts,
                            input.explore_state.selected_genre_id,
                            palette,
                            motion,
                            genre_group,
                        );
                        needs_repaint |= genre_rep;
                        if let Some(genre_id) =
                            picked_genre.filter(|id| *id != input.explore_state.selected_genre_id)
                        {
                            actions.select_explore_genre = Some(genre_id);
                        }
                    });

                render_vibes(
                    ui,
                    palette,
                    lang,
                    card_r,
                    classic,
                    is_dark,
                    queue_open,
                    reset_scroll,
                    input,
                    actions,
                    open_external_url,
                );

                let tracks = input
                    .explore_state
                    .current_page()
                    .map_or(&[][..], |page| page.tracks.as_slice());
                let chart_key = (
                    input.explore_state.kind,
                    input.explore_state.selected_genre_id,
                );
                let explore_loading =
                    input.explore_state.loading_key == Some(chart_key) && tracks.is_empty();
                let content_since = crate::ui::arrive::group(
                    ui,
                    (
                        "m3e_explore_content",
                        input.explore_state.kind,
                        input.explore_state.selected_genre_id,
                        !tracks.is_empty(),
                    ),
                );
                let stable_min_h = (ui.available_height() - 16.0).clamp(260.0, 420.0);
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(stable_min_h);
                        let active_genre_lbl = EXPLORE_GENRES
                            .iter()
                            .find(|g| g.id == input.explore_state.selected_genre_id)
                            .map(|g| i18n::explore_genre_label(lang, g))
                            .unwrap_or(input.explore_state.selected_genre_id);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(
                                RichText::new(i18n::chart_kind_label(
                                    lang,
                                    input.explore_state.kind,
                                ))
                                .font(font_display_round(ui.ctx(), 20.0))
                                .color(palette.on_surface),
                            );
                            ui.label(
                                RichText::new(format!("· {active_genre_lbl}"))
                                    .font(font_body(ui.ctx(), 14.0))
                                    .color(palette.on_surface_variant),
                            );
                        });
                        ui.add_space(6.0);
                        if explore_loading {
                            render_two_column_track_skeleton(ui, palette);
                            return;
                        }
                        if tracks.is_empty() {
                            ui.label(
                                RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                    .font(font_body(ui.ctx(), 14.0))
                                    .color(palette.on_surface_variant),
                            );
                            return;
                        }

                        crate::ui::arrive::item(
                            ui,
                            content_since,
                            0,
                            crate::ui::arrive::RISE,
                            |ui| {
                                let ranked_start = if tracks.len() >= 3 {
                                    render_podium(
                                        ui,
                                        tracks,
                                        palette,
                                        lang,
                                        is_dark,
                                        classic,
                                        queue_open,
                                        input,
                                        actions,
                                        open_external_url,
                                    );
                                    3
                                } else {
                                    0
                                };
                                // 2-column numbered chart rows: Explicit Rect Allocation + Strict Clip + Row Dissolve.
                                let gap = 14.0;
                                let avail_w = ui.available_width().max(260.0);
                                let list_id = Id::new("m3e_explore_drag");
                                for pair_start in (ranked_start..tracks.len()).step_by(2) {
                                    let (full_row_rect, _) =
                                        ui.allocate_exact_size(vec2(avail_w, 60.0), Sense::hover());
                                    if !ui.is_rect_visible(full_row_rect) {
                                        ui.add_space(6.0);
                                        continue;
                                    }
                                    let (left_rect, right_rect) =
                                        split_two_column_row(full_row_rect, gap);
                                    for (col, cell_rect) in
                                        [left_rect, right_rect].into_iter().enumerate()
                                    {
                                        let idx = pair_start + col;
                                        if idx >= tracks.len() {
                                            break;
                                        }
                                        let track = &tracks[idx];
                                        crate::ui::classic::queue::child_no_advance(
                                            ui,
                                            UiBuilder::new()
                                                .id_salt(("m3e_explore_cell", idx))
                                                .max_rect(cell_rect),
                                            |ui| {
                                                ui.set_clip_rect(
                                                    cell_rect.intersect(ui.clip_rect()),
                                                );
                                                if queue_open {
                                                    crate::ui::row_drag::grip_rect(
                                                        ui,
                                                        input.row_drag,
                                                        list_id,
                                                        idx,
                                                        track,
                                                        cell_rect,
                                                    );
                                                }
                                                let resp = ui
                                                    .interact(
                                                        cell_rect,
                                                        ui.id().with(("m3e_explore_click", idx)),
                                                        Sense::click(),
                                                    )
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                let is_active = input
                                                    .state
                                                    .active_track
                                                    .as_ref()
                                                    .is_some_and(|t| t.id == track.id);
                                                if is_active || resp.hovered() {
                                                    let bg = if is_active {
                                                        palette.secondary_container
                                                    } else {
                                                        unorm_tint(palette.on_surface, 0.08)
                                                    };
                                                    ui.painter().rect_filled(
                                                        cell_rect,
                                                        CornerRadius::same(14),
                                                        bg,
                                                    );
                                                }

                                                ui.painter().text(
                                                    pos2(
                                                        cell_rect.left() + 18.0,
                                                        cell_rect.center().y,
                                                    ),
                                                    Align2::CENTER_CENTER,
                                                    format!("{:02}", idx + 1),
                                                    font_display(ui.ctx(), 17.0),
                                                    palette.tertiary,
                                                );
                                                let thumb_rect = Rect::from_center_size(
                                                    pos2(
                                                        cell_rect.left() + 56.0,
                                                        cell_rect.center().y,
                                                    ),
                                                    vec2(42.0, 42.0),
                                                );
                                                paint_simple_thumb(
                                                    ui,
                                                    thumb_rect,
                                                    track.artwork_url.as_deref(),
                                                    input.artwork,
                                                    palette,
                                                );

                                                let chip_txt =
                                                    format_duration_ms(track.duration_ms);
                                                let chip_fg = palette.on_primary_container;
                                                let chip_g = ui.painter().layout_no_wrap(
                                                    chip_txt,
                                                    font_mono_bold(ui.ctx(), 10.5),
                                                    chip_fg,
                                                );
                                                let chip_w = chip_g.size().x + 14.0;
                                                let chip_rect = Rect::from_center_size(
                                                    pos2(
                                                        (cell_rect.right() - chip_w * 0.5 - 8.0)
                                                            .max(
                                                                thumb_rect.right()
                                                                    + chip_w * 0.5
                                                                    + 16.0,
                                                            ),
                                                        cell_rect.center().y,
                                                    ),
                                                    vec2(chip_w, 22.0),
                                                );
                                                ui.painter().rect_filled(
                                                    chip_rect,
                                                    CornerRadius::same(11),
                                                    palette.primary_container,
                                                );
                                                ui.painter().galley(
                                                    chip_rect.center() - chip_g.size() * 0.5,
                                                    chip_g,
                                                    chip_fg,
                                                );

                                                let text_left = thumb_rect.right() + 10.0;
                                                let text_right =
                                                    (chip_rect.left() - 8.0).max(text_left + 12.0);
                                                let text_rect = Rect::from_min_max(
                                                    pos2(text_left, cell_rect.top() + 6.0),
                                                    pos2(text_right, cell_rect.bottom() - 6.0),
                                                );
                                                let mut artist_clicked = false;
                                                crate::ui::classic::queue::child_no_advance(
                                                    ui,
                                                    UiBuilder::new()
                                                        .id_salt(("m3e_explore_row", idx))
                                                        .max_rect(text_rect)
                                                        .layout(Layout::top_down(Align::LEFT)),
                                                    |ui| {
                                                        ui.set_clip_rect(
                                                            text_rect.intersect(ui.clip_rect()),
                                                        );
                                                        ui.spacing_mut().item_spacing.y = 2.0;
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&track.title)
                                                                    .font(font_semibold(
                                                                        ui.ctx(),
                                                                        13.0,
                                                                    ))
                                                                    .color(palette.on_surface),
                                                            )
                                                            .truncate(),
                                                        );
                                                        let link_col = palette.primary;
                                                        let art_col = if ui
                                                            .rect_contains_pointer(text_rect)
                                                            || is_active
                                                        {
                                                            link_col
                                                        } else {
                                                            palette.on_surface_variant
                                                        };
                                                        let art_resp = controls::render_artist_link(
                                                            ui,
                                                            &track.artist,
                                                            art_col,
                                                            link_col,
                                                            is_active,
                                                            1.0,
                                                        );
                                                        if art_resp.clicked() {
                                                            actions.open_artist_by_name = Some((
                                                                track.artist.clone(),
                                                                track.permalink_url.clone(),
                                                            ));
                                                            artist_clicked = true;
                                                        }
                                                    },
                                                );
                                                let menu_active = render_m3e_track_context_menu(
                                                    ui.ctx(),
                                                    ui.id().with((list_id, "menu", idx, track.id)),
                                                    &resp,
                                                    None,
                                                    track,
                                                    palette,
                                                    lang,
                                                    input.liked_ids,
                                                    input.downloads,
                                                    actions,
                                                    open_external_url,
                                                );
                                                if resp.clicked() && !artist_clicked && !menu_active
                                                {
                                                    actions.set_queue_and_play =
                                                        Some((tracks.to_vec(), idx));
                                                }
                                            },
                                        );
                                    }
                                    ui.add_space(6.0);
                                }
                                if queue_open {
                                    crate::ui::row_drag::carry(
                                        ui,
                                        input.row_drag,
                                        list_id,
                                        &m3e_drag_theme(&classic.theme, palette, is_dark),
                                        input.artwork,
                                    );
                                }

                                if input
                                    .explore_state
                                    .current_page()
                                    .is_some_and(|p| p.next_href.is_some())
                                {
                                    ui.add_space(8.0);
                                    if m3e_pill_action_button(
                                        ui,
                                        i18n::tr(lang, "Tải thêm", "Load more"),
                                        false,
                                        palette.primary,
                                        palette.on_primary,
                                        palette.surface_container_high,
                                        palette.on_surface,
                                        34.0,
                                    )
                                    .clicked()
                                    {
                                        actions.load_more_explore = true;
                                    }
                                }
                            },
                        );
                    });
            });
        },
    );
    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn render_vibes(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    classic: &ClassicShell,
    is_dark: bool,
    queue_open: bool,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let explore = input.explore_state;
    let selected = explore.selected_vibe_id;
    let loading = explore.loading_vibe == Some(selected);
    let tracks = explore
        .tracks_by_vibe
        .get(selected)
        .map_or(&[][..], Vec::as_slice);
    Frame::new()
        .fill(palette.surface_container_low)
        .corner_radius(card_r)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(i18n::tr(lang, "Tâm trạng & Không khí", "Mood & Vibes"))
                    .font(font_display_round(ui.ctx(), 19.0))
                    .color(palette.on_surface),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let accents = [
                    palette.primary,
                    palette.secondary,
                    palette.tertiary,
                    palette.primary_container,
                    palette.secondary_container,
                    palette.tertiary_container,
                ];
                for (vibe, accent) in EXPLORE_VIBES.iter().zip(accents) {
                    let active = selected == vibe.id;
                    let label = match vibe.id {
                        "ballad_viet" => i18n::tr(lang, vibe.label, "Vietnamese Ballads"),
                        "late_night" => i18n::tr(lang, vibe.label, "Late Night"),
                        _ => vibe.label,
                    };
                    let (fill, ink) = if active {
                        (palette.secondary_container, palette.on_secondary_container)
                    } else {
                        (palette.surface_container, palette.on_surface)
                    };
                    let font = font_semibold(ui.ctx(), 13.0);
                    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
                    let (rect, click) =
                        ui.allocate_exact_size(vec2(galley.size().x + 34.0, 50.0), Sense::click());
                    let click = click.on_hover_cursor(CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(16),
                        mix_rgb(fill, ink, m3e_state_layer_alpha(&click)),
                    );
                    let stripe = Rect::from_center_size(
                        pos2(rect.left() + 10.0, rect.center().y),
                        vec2(4.0, 26.0),
                    );
                    let accent = if active && accent == palette.secondary_container {
                        palette.secondary
                    } else {
                        accent
                    };
                    ui.painter()
                        .rect_filled(stripe, CornerRadius::same(2), accent);
                    ui.painter().with_clip_rect(rect).galley(
                        pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
                        galley,
                        ink,
                    );
                    if click.clicked() {
                        actions.select_explore_vibe = Some(vibe.id);
                    }
                }
            });
            if tracks.is_empty() {
                if loading {
                    ui.label(
                        RichText::new(i18n::tr(lang, "Đang tải bài hát…", "Loading tracks…"))
                            .font(font_body(ui.ctx(), 13.0))
                            .color(palette.on_surface_variant),
                    );
                }
                return;
            }

            let since = crate::ui::arrive::group(ui, ("m3e_explore_vibe_content", selected));
            crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                let shelf_id = selected;
                let list = Id::new(("m3e_explore_vibe_drag", selected));
                render_m3e_shelf_header(
                    ui,
                    palette,
                    &classic.theme,
                    i18n::tr(lang, "Bài hát", "Tracks"),
                    shelf_id,
                );
                let mut rows = DiscoveryTrackUi::new(
                    palette,
                    lang,
                    queue_open,
                    input,
                    actions,
                    open_external_url,
                );
                SmoothShelf::new(shelf_id, &classic.theme)
                    .card_stride(308.0)
                    .reset(reset_scroll)
                    .drag_scroll(!queue_open)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (index, track) in tracks.iter().enumerate() {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(300.0, 54.0), Sense::hover());
                                let tile = DiscoveryTrackTile::compact(rect, 42.0, true, palette);
                                if rows.tile(ui, list, index, track, tile) {
                                    rows.actions.set_queue_and_play =
                                        Some((tracks.to_vec(), index));
                                }
                            }
                        });
                        rows.carry(ui, list, classic, is_dark);
                    });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_podium(
    ui: &mut Ui,
    tracks: &[Track],
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    queue_open: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let width = ui.available_width();
    let columns = if width >= 860.0 {
        3
    } else if width >= 540.0 {
        2
    } else {
        1
    };
    let gap = 12.0;
    let card_width = (width - gap * (columns - 1) as f32) / columns as f32;
    let height = 146.0;
    let tones = [
        [
            palette.primary_container,
            palette.on_primary_container,
            palette.on_primary_container,
        ],
        [
            palette.secondary_container,
            palette.on_secondary_container,
            palette.on_secondary_container,
        ],
        [
            palette.tertiary_container,
            palette.on_tertiary_container,
            palette.on_tertiary_container,
        ],
    ];
    let list = Id::new("m3e_explore_podium_drag");
    let mut rows =
        DiscoveryTrackUi::new(palette, lang, queue_open, input, actions, open_external_url);
    for start in (0..3).step_by(columns) {
        let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for index in start..(start + columns).min(3) {
            let track = &tracks[index];
            let card = Rect::from_min_size(
                row.min + vec2((index - start) as f32 * (card_width + gap), 0.0),
                vec2(card_width, height),
            );
            if !ui.is_rect_visible(card) {
                continue;
            }
            let art = Rect::from_min_size(card.min + vec2(14.0, 64.0), vec2(60.0, 60.0));
            let labels = Rect::from_min_max(
                pos2(art.right() + 12.0, art.top()),
                pos2(card.right() - 12.0, art.top() + 36.0),
            );
            let tile = DiscoveryTrackTile {
                rect: card,
                art,
                labels,
                controls: Some(pos2(card.right() - 48.0, card.bottom() - 24.0)),
                colors: tones[index],
                radius: 24,
            };
            if rows.tile(ui, list, index, track, tile) {
                rows.actions.set_queue_and_play = Some((tracks.to_vec(), index));
            }

            let rank = ["01", "02", "03"][index];
            let rank_rect = Rect::from_min_size(card.min + vec2(14.0, 8.0), vec2(76.0, 52.0));
            paint_shelf_label(
                ui,
                rank,
                rank_rect,
                font_display(ui.ctx(), 38.0),
                tones[index][1],
                Align2::LEFT_CENTER,
                1,
            );
            let duration = ui.painter().layout_no_wrap(
                format_duration_ms(track.duration_ms),
                font_mono_bold(ui.ctx(), 10.5),
                palette.on_surface,
            );
            let pill = Rect::from_min_size(
                pos2(labels.left(), card.bottom() - 35.0),
                vec2(duration.size().x + 16.0, 22.0),
            );
            if pill.right() <= card.right() - 62.0 {
                ui.painter()
                    .rect_filled(pill, CornerRadius::same(11), palette.surface_container);
                ui.painter().galley(
                    pill.center() - duration.size() * 0.5,
                    duration,
                    palette.on_surface,
                );
            }
        }
    }
    rows.carry(ui, list, classic, is_dark);
}
