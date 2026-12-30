//! Home hero and discovery shelves.

use std::collections::{HashMap, HashSet};

use bong::config::{AppLanguage, M3eMotionPreset};
use bong::models::{ArtistSummary, PlayHistoryEntry, PlaylistSummary, Track};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText,
    Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::shelf::{self, SmoothShelf};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts::font_display_tall;
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::state::{AccountUiState, HomeFeedState, ViewsActions, format_duration_ms};

use super::color::M3ePalette;
use super::controls::{self, corner_u8, m3e_state_layer_alpha};
use super::focus::m3e_drag_theme;
use super::motion::{FAST_SPATIAL, Spring1D};
use super::shapes::{self, HoverMorphTileState, M3eShapeKind, paint_hover_morph_tile};
use super::shell::{
    DiscoveryTrackTile, DiscoveryTrackUi, SHELF_CARD_GAP, SHELF_CARD_H, SHELF_CARD_W, font_body,
    font_display_round, font_semibold, m3e_page_content_margin, m3e_page_scroll, paint_shelf_label,
    paint_simple_thumb, render_m3e_track_context_menu, split_two_column_row,
};

#[derive(Default)]
pub(super) struct HomeRenderCache {
    mixed_shelves: Vec<HomeMixedShelf>,
    recent: Vec<(PlayHistoryEntry, Track)>,
}

#[derive(Default)]
pub(super) struct HomeMixedShelf {
    pub(super) id: String,
    source: Option<(AppLanguage, String)>,
    pub(super) title: String,
}

impl HomeMixedShelf {
    pub(super) fn update(&mut self, index: usize, title: &str, lang: AppLanguage) {
        if self.id.is_empty() {
            self.id = format!("m3e_home_mix_{index}");
        }
        if self
            .source
            .as_ref()
            .is_none_or(|(old_lang, old)| *old_lang != lang || old != title)
        {
            self.title = i18n::localize_soundcloud_shelf_title(title, lang);
            self.source = Some((lang, title.to_owned()));
        }
    }
}

pub(super) fn unique_shelf_items<'a, T, const N: usize>(
    mut items: impl Iterator<Item = &'a T>,
    id: impl Fn(&T) -> u64,
) -> Option<([&'a T; N], usize)> {
    if N == 0 {
        return None;
    }
    let first = items.next()?;
    let mut unique = [first; N];
    let mut len = 0;
    for item in std::iter::once(first).chain(items) {
        let item_id = id(item);
        if !unique[..len].iter().any(|previous| id(previous) == item_id) {
            unique[len] = item;
            len += 1;
            if len == N {
                break;
            }
        }
    }
    Some((unique, len))
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_mixed_selection_card(
    ui: &mut egui::Ui,
    since: Option<f64>,
    arrive_idx: usize,
    shelf: &bong::models::MixedSelection,
    cached: &HomeMixedShelf,
    palette: &M3ePalette,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    featured: bool,
) -> bool {
    let mut hover_repaint = false;
    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
        shelf_frame(ui, palette, card_r, |ui| {
            render_m3e_shelf_header(ui, palette, &classic.theme, &cached.title, &cached.id);
            ui.add_space(10.0);
            hover_repaint |= render_m3e_playlist_shelf(
                ui,
                &cached.id,
                &classic.theme,
                &shelf.playlists,
                palette,
                motion,
                dt,
                classic.appearance.m3e.backdrop_seed,
                queue_open,
                reset_scroll,
                hover_tiles,
                artwork,
                actions,
                featured,
            );
        });
    });
    hover_repaint
}

fn home_time_greeting(hour: u8, lang: AppLanguage) -> &'static str {
    let key = match hour {
        5..=11 => M3eTextKey::GoodMorning,
        12..=17 => M3eTextKey::GoodAfternoon,
        18..=21 => M3eTextKey::GoodEvening,
        _ => M3eTextKey::GoodNight,
    };
    i18n::m3e_text(lang, key)
}

pub(crate) fn resolve_home_greeting_name<'a>(
    account: &'a crate::ui::state::AccountUiState,
    m3e: &'a bong::config::M3eConfig,
    lang: AppLanguage,
) -> &'a str {
    if account.is_signed_in() {
        if let Some(name) = account
            .profile
            .as_ref()
            .map(|p| p.display_name().trim())
            .filter(|s| !s.is_empty())
        {
            return name;
        }
    }
    m3e.resolved_guest_display_name(lang)
}

#[cfg(test)]
pub(crate) fn home_shelf_order_keys(
    is_signed_in: bool,
    has_more_like: bool,
    has_recent: bool,
    has_quick_picks: bool,
    has_singles: bool,
    remaining_count: usize,
) -> Vec<&'static str> {
    let mut keys = Vec::new();
    if is_signed_in && has_more_like {
        keys.push("more_of_what_you_like");
    }
    if has_recent {
        keys.push("recent");
    }
    if has_quick_picks {
        keys.push("quick_picks");
    }
    if has_singles {
        keys.push("single_tracks");
    }
    keys.extend(std::iter::repeat_n("mixed_selection", remaining_count));
    keys
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_home_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    shuffle_hover: &mut Spring1D,
    cache: &mut HomeRenderCache,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> (bool, Option<std::time::Duration>) {
    let mut hover_repaint = false;
    let is_signed_in = input.account.is_signed_in();
    let local_dt = bong::db::local_now();
    let coarse_clock = (input.window_visible && !input.window_minimized)
        .then(|| std::time::Duration::from_secs((60 - local_dt.second.min(59)).max(1) as u64));
    let greeting_name =
        super::shell::resolve_home_greeting_name(input.account, &classic.appearance.m3e, lang);
    let greeting_line = format!(
        "{}, {greeting_name}",
        home_time_greeting(local_dt.hour, lang)
    );
    let (hour, minute) = (local_dt.hour, local_dt.minute);
    let hero_clock_and_date = match lang {
        AppLanguage::Vi => {
            const WD: [&str; 7] = [
                "Chủ nhật",
                "Thứ hai",
                "Thứ ba",
                "Thứ tư",
                "Thứ năm",
                "Thứ sáu",
                "Thứ bảy",
            ];
            let wd = WD[usize::from(local_dt.weekday.min(6))];
            format!(
                "{hour:02}:{minute:02} · {wd}, {:02}/{:02}",
                local_dt.day, local_dt.month
            )
        }
        AppLanguage::En => {
            const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            const MON: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let wd = WD[usize::from(local_dt.weekday.min(6))];
            let mon = MON[usize::from(local_dt.month.saturating_sub(1).min(11))];
            format!("{hour:02}:{minute:02} · {wd}, {mon} {}", local_dt.day)
        }
    };

    let mixed_shelves = input
        .home_feed
        .mixed_selections
        .iter()
        .filter(|s| !s.playlists.is_empty())
        .enumerate();
    let is_personalized = |shelf: &bong::models::MixedSelection| {
        shelf
            .title
            .trim()
            .eq_ignore_ascii_case("more of what you like")
    };
    for (idx, shelf) in mixed_shelves.clone() {
        if idx == cache.mixed_shelves.len() {
            cache.mixed_shelves.push(HomeMixedShelf::default());
        }
        cache.mixed_shelves[idx].update(idx, &shelf.title, lang);
    }
    let recent = unique_shelf_items::<_, 8>(input.history.iter(), |entry| entry.track_id);
    let recent_entries = recent
        .as_ref()
        .map_or(&[][..], |(entries, len)| &entries[..*len]);
    if cache
        .recent
        .iter()
        .map(|(entry, _)| entry)
        .ne(recent_entries.iter().copied())
    {
        cache.recent.clear();
        cache.recent.extend(
            recent_entries
                .iter()
                .copied()
                .map(|entry| (entry.clone(), entry.to_track())),
        );
    }

    let qp_skip = if input.home_feed.quick_picks.len() > 6 {
        4
    } else {
        0
    };
    let singles = unique_shelf_items::<_, 12>(
        input
            .home_feed
            .quick_picks
            .iter()
            .skip(qp_skip)
            .chain(input.liked_tracks)
            .chain(&input.home_feed.quick_picks),
        |track| track.id,
    );
    let single_tracks = singles
        .as_ref()
        .map_or(&[][..], |(tracks, len)| &tracks[..*len]);

    let since = crate::ui::arrive::group(ui, "m3e_home_group");
    m3e_page_scroll(
        ui,
        "m3e_home_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
            m3e_page_content_margin(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 16.0;

                // Expressive M3E Home Hero (`primary_container` tonal depth, unboxed metadata,
                // DisplayRound greeting, time-of-day emblem, 2.5D morph preview, and `primary` Shuffle CTA).
                crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                    Frame::new()
                        .fill(palette.primary_container)
                        .corner_radius(card_r)
                        .inner_margin(Margin::symmetric(24, 22))
                        .show(ui, |ui| {
                            let hero_w = ui.available_width().max(280.0);
                            ui.set_width(hero_w);
                            let hero_content_h = 104.0_f32;
                            let inner_start = ui.cursor().min;
                            let hero_card_rect = Rect::from_min_size(
                                inner_start - vec2(24.0, 22.0),
                                vec2(hero_w + 48.0, hero_content_h + 44.0),
                            );
                            let hero_visible = ui.is_rect_visible(hero_card_rect);
                            if hero_visible {
                                shapes::paint_rounded_clipped_shape_rotated(
                                    ui.painter(),
                                    Rect::from_center_size(
                                        pos2(
                                            hero_card_rect.right() - 48.0,
                                            hero_card_rect.top() + 24.0,
                                        ),
                                        Vec2::splat(168.0),
                                    ),
                                    M3eShapeKind::SoftBurst,
                                    0.0,
                                    hero_card_rect,
                                    card_r,
                                    unorm_tint(palette.primary, 0.14),
                                );
                                shapes::paint_rounded_clipped_shape_rotated(
                                    ui.painter(),
                                    Rect::from_center_size(
                                        pos2(
                                            hero_card_rect.left() + 62.0,
                                            hero_card_rect.bottom() - 8.0,
                                        ),
                                        Vec2::splat(124.0),
                                    ),
                                    M3eShapeKind::Cookie9,
                                    0.0,
                                    hero_card_rect,
                                    card_r,
                                    unorm_tint(palette.on_primary_container, 0.05),
                                );
                            }

                            let show_collage = hero_w >= 720.0;
                            let mut preview_art = [(0_u64, None); 3];
                            let mut art_count = 0;
                            for (id, url) in recent_entries
                                .iter()
                                .map(|h| (h.track_id, h.artwork_url.as_deref()))
                                .chain(
                                    input
                                        .home_feed
                                        .quick_picks
                                        .iter()
                                        .map(|t| (t.id, t.artwork_url.as_deref())),
                                )
                                .chain(
                                    input
                                        .liked_tracks
                                        .iter()
                                        .map(|t| (t.id, t.artwork_url.as_deref())),
                                )
                            {
                                if !preview_art[..art_count].iter().any(|(seen, _)| *seen == id) {
                                    preview_art[art_count] = (id, url);
                                    art_count += 1;
                                    if art_count == preview_art.len() {
                                        break;
                                    }
                                }
                            }

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 16.0;
                                let cta_lbl = i18n::m3e_text(lang, M3eTextKey::PlayShuffleNow);
                                let cta_font = font_semibold(ui.ctx(), 13.5);
                                let cta_g = ui.painter().layout_no_wrap(
                                    cta_lbl.to_string(),
                                    cta_font.clone(),
                                    palette.on_primary,
                                );
                                let cta_w = (cta_g.size().x + 56.0).max(128.0);
                                let collage_w = if show_collage { 152.0 } else { 0.0 };
                                let right_reserve = cta_w
                                    + if show_collage { collage_w + 18.0 } else { 0.0 }
                                    + 16.0;
                                let left_w = (hero_w - right_reserve).max(180.0);

                                ui.allocate_ui_with_layout(
                                    vec2(left_w, hero_content_h),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_max_width(left_w);
                                        ui.spacing_mut().item_spacing.y = 6.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 12.0;
                                            let (badge_r, _) = ui.allocate_exact_size(
                                                vec2(38.0, 38.0),
                                                Sense::hover(),
                                            );
                                            shapes::paint_time_of_day_emblem(
                                                ui.painter(),
                                                badge_r.center(),
                                                19.0,
                                                local_dt.hour,
                                                palette.primary,
                                                palette.on_primary_container,
                                            );
                                            ui.label(
                                                RichText::new(hero_clock_and_date)
                                                    .font(controls::font_mono_bold(ui.ctx(), 12.0))
                                                    .color(unorm_tint(
                                                        palette.on_primary_container,
                                                        0.86,
                                                    )),
                                            );
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(greeting_line)
                                                    .font(font_display_round(ui.ctx(), 35.0))
                                                    .color(palette.on_primary_container),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        ui.label(
                                        RichText::new(i18n::tr(
                                            lang,
                                            "Tuyển chọn nhanh & danh sách phát dành riêng cho bạn",
                                            "Curated mixes and quick picks tailored for you",
                                        ))
                                        .font(font_body(ui.ctx(), 14.5))
                                        .color(unorm_tint(palette.on_primary_container, 0.84)),
                                    );
                                    },
                                );

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 18.0;

                                    let (btn_rect, btn_resp) =
                                        ui.allocate_exact_size(vec2(cta_w, 42.0), Sense::click());
                                    let btn_resp =
                                        btn_resp.on_hover_cursor(CursorIcon::PointingHand);
                                    shuffle_hover.set_spec(FAST_SPATIAL);
                                    shuffle_hover.set_target(if btn_resp.hovered() {
                                        1.0
                                    } else {
                                        0.0
                                    });
                                    hover_repaint |= shuffle_hover.step(dt);
                                    let morph_t = shuffle_hover.value.clamp(0.0, 1.0);
                                    let corner_r = corner_u8(21.0 + (12.0 - 21.0) * morph_t);
                                    ui.painter().rect_filled(
                                        btn_rect,
                                        corner_r,
                                        mix_rgb(
                                            palette.primary,
                                            palette.on_primary,
                                            m3e_state_layer_alpha(&btn_resp),
                                        ),
                                    );
                                    let content_w = 16.0 + 8.0 + cta_g.size().x;
                                    let start_x = btn_rect.center().x - content_w * 0.5;
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::Shuffle,
                                        pos2(
                                            start_x + 8.0,
                                            btn_rect.center().y
                                                + controls::icon_baseline_offset_y(13.5),
                                        ),
                                        16.0,
                                        palette.on_primary,
                                    );
                                    ui.painter().galley(
                                        pos2(
                                            start_x + 24.0,
                                            btn_rect.center().y - cta_g.size().y * 0.5,
                                        ),
                                        cta_g,
                                        palette.on_primary,
                                    );
                                    if btn_resp.clicked() {
                                        let shuffle_pool: Vec<Track> =
                                            if !input.home_feed.quick_picks.is_empty() {
                                                input.home_feed.quick_picks.clone()
                                            } else if !input.liked_tracks.is_empty() {
                                                input.liked_tracks.to_vec()
                                            } else {
                                                input
                                                    .history
                                                    .iter()
                                                    .map(PlayHistoryEntry::to_track)
                                                    .collect()
                                            };
                                        if !shuffle_pool.is_empty() {
                                            let idx = (ui.input(|i| i.time * 1000.0) as usize)
                                                % shuffle_pool.len();
                                            actions.set_queue_and_play = Some((shuffle_pool, idx));
                                        }
                                    }

                                    if show_collage && hero_visible {
                                        let (col_rect, _) = ui
                                            .allocate_exact_size(vec2(148.0, 68.0), Sense::hover());
                                        let kinds = [
                                            M3eShapeKind::Flower,
                                            M3eShapeKind::Cookie9,
                                            M3eShapeKind::Clover4,
                                        ];
                                        let dims = [50.0_f32, 58.0, 52.0];
                                        let offsets =
                                            [vec2(0.0, 9.0), vec2(44.0, 2.0), vec2(92.0, 10.0)];
                                        let fallbacks = [
                                            palette.secondary_container,
                                            palette.tertiary_container,
                                            palette.surface_container_high,
                                        ];
                                        for idx in 0..3 {
                                            let tile_rect = Rect::from_min_size(
                                                col_rect.min + offsets[idx],
                                                Vec2::splat(dims[idx]),
                                            );
                                            shapes::paint_morphed_artwork(
                                                ui.painter(),
                                                tile_rect.translate(vec2(0.0, 4.0)),
                                                kinds[idx].polygon(),
                                                None,
                                                unorm_black(0.20),
                                                Color32::WHITE,
                                            );
                                            let tex_id = preview_art[idx].1.and_then(|u| {
                                                input.artwork.get_or_request(ui.ctx(), u)
                                            });
                                            shapes::paint_morphed_artwork(
                                                ui.painter(),
                                                tile_rect,
                                                kinds[idx].polygon(),
                                                tex_id,
                                                fallbacks[idx],
                                                Color32::WHITE,
                                            );
                                            if tex_id.is_none() {
                                                vector::paint_icon(
                                                    ui.painter(),
                                                    IconKey::MusicNote,
                                                    tile_rect.center(),
                                                    18.0,
                                                    palette.on_secondary_container,
                                                );
                                            }
                                        }
                                    } else if show_collage {
                                        let _ = ui
                                            .allocate_exact_size(vec2(148.0, 68.0), Sense::hover());
                                    }
                                });
                            });
                        });
                });

                let mut arrive_idx = 1usize;

                let featured_index = mixed_shelves
                    .clone()
                    .find(|(_, shelf)| !is_signed_in || is_personalized(shelf))
                    .map(|(index, _)| index);
                let mut render_featured =
                    |ui: &mut Ui, index, artwork: &mut ArtworkCache, actions: &mut ViewsActions| {
                        if let Some((s_idx, shelf)) = mixed_shelves
                            .clone()
                            .find(|(i, _)| Some(*i) == featured_index)
                        {
                            let repaint = render_m3e_mixed_selection_card(
                                ui,
                                since,
                                index,
                                shelf,
                                &cache.mixed_shelves[s_idx],
                                palette,
                                card_r,
                                motion,
                                dt,
                                classic,
                                queue_open,
                                reset_scroll,
                                hover_tiles,
                                artwork,
                                actions,
                                true,
                            );
                            return (true, repaint);
                        }
                        (false, false)
                    };

                if is_signed_in {
                    let (shown, repaint) = render_featured(ui, arrive_idx, input.artwork, actions);
                    arrive_idx += usize::from(shown);
                    hover_repaint |= repaint;
                }

                if !cache.recent.is_empty() {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        shelf_frame(ui, palette, card_r, |ui| {
                            render_recent(
                                ui,
                                &cache.recent,
                                palette,
                                lang,
                                classic,
                                is_dark,
                                queue_open,
                                reset_scroll,
                                input,
                                actions,
                                open_external_url,
                            );
                        });
                    });
                    arrive_idx += 1;
                }

                if !input.home_feed.quick_picks.is_empty() {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        ui.scope(|ui| {
                            // Keep a partial third column visible when twelve tracks are available.
                            ui.set_width(ui.available_width().min(960.0));
                            shelf_frame(ui, palette, card_r, |ui| {
                                render_quick_picks(
                                    ui,
                                    palette,
                                    lang,
                                    classic,
                                    is_dark,
                                    queue_open,
                                    reset_scroll,
                                    input,
                                    actions,
                                    open_external_url,
                                );
                            });
                        });
                    });
                    arrive_idx += 1;
                }

                if !is_signed_in {
                    let (shown, repaint) = render_featured(ui, arrive_idx, input.artwork, actions);
                    arrive_idx += usize::from(shown);
                    hover_repaint |= repaint;
                }

                if let Some(artists) = home_artists(input.account, input.home_feed) {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        shelf_frame(ui, palette, card_r, |ui| {
                            hover_repaint |= render_artists(
                                ui,
                                artists,
                                &input.home_feed.quick_picks,
                                palette,
                                lang,
                                classic,
                                queue_open,
                                reset_scroll,
                                motion,
                                dt,
                                hover_tiles,
                                input.artwork,
                                actions,
                            );
                        });
                    });
                    arrive_idx += 1;
                }

                if !single_tracks.is_empty() {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        Frame::new()
                            .fill(unorm_tint(palette.surface_container_low, 0.90))
                            .corner_radius(card_r)
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(i18n::m3e_text(lang, M3eTextKey::HomeSingles))
                                        .font(font_semibold(ui.ctx(), 17.0))
                                        .color(palette.on_surface),
                                );
                                ui.add_space(10.0);
                                render_home_single_tracks_grid(
                                    ui,
                                    single_tracks,
                                    input.state.active_track.as_ref().map(|t| t.id),
                                    palette,
                                    lang,
                                    is_dark,
                                    queue_open,
                                    input.liked_ids,
                                    input.downloads,
                                    &classic.theme,
                                    input.artwork,
                                    input.row_drag,
                                    actions,
                                    open_external_url,
                                );
                            });
                    });
                    arrive_idx += 1;
                }

                for (s_idx, shelf) in
                    mixed_shelves.filter(|(index, _)| Some(*index) != featured_index)
                {
                    hover_repaint |= render_m3e_mixed_selection_card(
                        ui,
                        since,
                        arrive_idx,
                        shelf,
                        &cache.mixed_shelves[s_idx],
                        palette,
                        card_r,
                        motion,
                        dt,
                        classic,
                        queue_open,
                        reset_scroll,
                        hover_tiles,
                        input.artwork,
                        actions,
                        false,
                    );
                    arrive_idx += 1;
                }

                if arrive_idx == 1 {
                    Frame::new()
                        .fill(unorm_tint(palette.surface_container_low, 0.88))
                        .corner_radius(card_r)
                        .inner_margin(Margin::same(24))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                    .font(font_body(ui.ctx(), 14.0))
                                    .color(palette.on_surface_variant),
                            );
                        });
                }
            });
        },
    );
    (hover_repaint, coarse_clock)
}

fn shelf_frame(
    ui: &mut Ui,
    palette: &M3ePalette,
    radius: CornerRadius,
    contents: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .fill(palette.surface_container_low)
        .corner_radius(radius)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

const RECENT_SHELF: &str = "m3e_home_recent";
const QUICK_PICKS_SHELF: &str = "m3e_home_quick_picks";
const ARTISTS_SHELF: &str = "m3e_home_artists";
const COMPACT_GAP: f32 = 6.0;

#[allow(clippy::too_many_arguments)]
fn render_recent(
    ui: &mut Ui,
    recent: &[(PlayHistoryEntry, Track)],
    palette: &M3ePalette,
    lang: AppLanguage,
    classic: &ClassicShell,
    is_dark: bool,
    queue_open: bool,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    render_m3e_shelf_header(
        ui,
        palette,
        &classic.theme,
        i18n::tr(lang, "Nghe gần đây", "Recently Played"),
        RECENT_SHELF,
    );
    ui.add_space(10.0);
    let width = ui.available_width();
    let columns = ((width + COMPACT_GAP) / 226.0).floor().clamp(2.0, 4.0);
    let tile_w = ((width - COMPACT_GAP * (columns - 1.0)) / columns)
        .floor()
        .max(140.0);
    let list = Id::new((RECENT_SHELF, "drag"));
    let mut rows =
        DiscoveryTrackUi::new(palette, lang, queue_open, input, actions, open_external_url);
    SmoothShelf::new(RECENT_SHELF, &classic.theme)
        .card_stride(tile_w + COMPACT_GAP)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            render_track_columns(
                ui,
                recent.len(),
                2,
                vec2(tile_w, 58.0),
                |ui, index, rect| {
                    let (entry, track) = &recent[index];
                    let tile = DiscoveryTrackTile::compact(rect, 44.0, false, palette);
                    if rows.tile(ui, list, index, track, tile) {
                        rows.actions.play_history_entry = Some(entry.clone());
                    }
                },
            );
            rows.carry(ui, list, classic, is_dark);
        });
}

#[allow(clippy::too_many_arguments)]
fn render_quick_picks(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    classic: &ClassicShell,
    is_dark: bool,
    queue_open: bool,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    render_m3e_shelf_header(
        ui,
        palette,
        &classic.theme,
        i18n::tr(lang, "Gợi ý nhanh", "Quick Picks"),
        QUICK_PICKS_SHELF,
    );
    ui.add_space(10.0);
    let column_w = 324.0;
    let list = Id::new((QUICK_PICKS_SHELF, "drag"));
    let tracks = &input.home_feed.quick_picks;
    let mut rows =
        DiscoveryTrackUi::new(palette, lang, queue_open, input, actions, open_external_url);
    SmoothShelf::new(QUICK_PICKS_SHELF, &classic.theme)
        .card_stride(column_w + COMPACT_GAP)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            render_track_columns(
                ui,
                tracks.len(),
                4,
                vec2(column_w, 54.0),
                |ui, index, rect| {
                    let tile = DiscoveryTrackTile::compact(rect, 42.0, true, palette);
                    if rows.tile(ui, list, index, &tracks[index], tile) {
                        rows.actions.set_queue_and_play = Some((tracks.clone(), index));
                    }
                },
            );
            rows.carry(ui, list, classic, is_dark);
        });
}

fn render_track_columns(
    ui: &mut Ui,
    count: usize,
    per_column: usize,
    size: Vec2,
    mut row: impl FnMut(&mut Ui, usize, Rect),
) {
    let stride = size + Vec2::splat(COMPACT_GAP);
    let columns = count.div_ceil(per_column);
    let grid_size = vec2(
        stride.x * columns as f32 - COMPACT_GAP,
        stride.y * count.min(per_column) as f32 - COMPACT_GAP,
    );
    let (grid, _) = ui.allocate_exact_size(grid_size, Sense::hover());
    for index in 0..count {
        let offset = vec2((index / per_column) as f32, (index % per_column) as f32);
        row(
            ui,
            index,
            Rect::from_min_size(grid.min + offset * stride, size),
        );
    }
}

#[derive(Clone, Copy)]
enum HomeArtist<'a> {
    Following(&'a ArtistSummary),
    Pick(&'a str),
}

impl<'a> HomeArtist<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Following(artist) => &artist.username,
            Self::Pick(name) => name,
        }
    }
}

const MAX_ARTISTS: usize = 24;

fn home_artists<'a>(
    account: &'a AccountUiState,
    feed: &'a HomeFeedState,
) -> Option<[Option<HomeArtist<'a>>; MAX_ARTISTS]> {
    let tracks = &feed.quick_picks;
    let followings = &account.followings.items;
    let mut artists = [None; MAX_ARTISTS];
    if account.is_signed_in() && !followings.is_empty() {
        for (slot, artist) in artists.iter_mut().zip(followings) {
            *slot = Some(HomeArtist::Following(artist));
        }
    } else {
        let mut len = 0;
        for name in feed
            .artist_pick_names
            .iter()
            .chain(tracks.iter().map(|track| &track.artist))
        {
            let name = name.trim();
            if !name.is_empty()
                && !artists[..len]
                    .iter()
                    .flatten()
                    .any(|a| a.name().eq_ignore_ascii_case(name))
            {
                artists[len] = Some(HomeArtist::Pick(name));
                len += 1;
                if len == MAX_ARTISTS {
                    break;
                }
            }
        }
    }
    artists[0].is_some().then_some(artists)
}

#[allow(clippy::too_many_arguments)]
fn render_artists(
    ui: &mut Ui,
    artists: [Option<HomeArtist<'_>>; MAX_ARTISTS],
    tracks: &[Track],
    palette: &M3ePalette,
    lang: AppLanguage,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    motion: M3eMotionPreset,
    dt: f32,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let mut repaint = false;
    render_m3e_shelf_header(
        ui,
        palette,
        &classic.theme,
        i18n::tr(lang, "Nghệ sĩ nổi bật", "Featured Artists"),
        ARTISTS_SHELF,
    );
    ui.add_space(10.0);
    SmoothShelf::new(ARTISTS_SHELF, &classic.theme)
        .card_stride(126.0 + SHELF_CARD_GAP)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SHELF_CARD_GAP;
                for artist in artists.into_iter().flatten() {
                    let name = artist.name();
                    let (card, response) =
                        ui.allocate_exact_size(vec2(126.0, 142.0), Sense::click());
                    if !ui.is_rect_visible(card) {
                        continue;
                    }
                    let response = response.on_hover_cursor(CursorIcon::PointingHand);
                    let target = match artist {
                        HomeArtist::Following(profile) => profile.avatar_url.as_deref(),
                        HomeArtist::Pick(_) => None,
                    };
                    let matching_tracks = || {
                        tracks
                            .iter()
                            .filter(|track| track.artist.trim().eq_ignore_ascii_case(name))
                    };
                    let url = target.or_else(|| {
                        matching_tracks().find_map(|track| track.artwork_url.as_deref())
                    });
                    let key = Id::new((ARTISTS_SHELF, name)).value();
                    let st = hover_tiles.entry(key).or_default();
                    repaint |= st.step(response.hovered(), motion, dt);
                    let t = st.hover_spring.value.clamp(0.0, 1.0);
                    let art = Rect::from_center_size(
                        pos2(card.center().x, card.top() + 54.0),
                        Vec2::splat(100.0),
                    );
                    let tex = url.and_then(|url| artwork.get_or_request(ui.ctx(), url));
                    let fill = mix_rgb(
                        palette.secondary_container,
                        palette.on_secondary_container,
                        0.08 * t,
                    );
                    if t > 0.002 {
                        let shape = shapes::morph_shapes(
                            M3eShapeKind::Circle.polygon(),
                            M3eShapeKind::Squircle.polygon(),
                            0.16 * t,
                        );
                        shapes::paint_morphed_artwork(
                            ui.painter(),
                            art,
                            &shape,
                            tex,
                            fill,
                            Color32::WHITE,
                        );
                    } else {
                        shapes::paint_rounded_artwork(
                            ui.painter(),
                            art,
                            CornerRadius::same(50),
                            tex,
                            fill,
                            Color32::WHITE,
                        );
                    }
                    if tex.is_none() {
                        vector::paint_icon(
                            ui.painter(),
                            IconKey::Artist,
                            art.center(),
                            26.0,
                            palette.on_secondary_container,
                        );
                    }
                    paint_shelf_label(
                        ui,
                        name,
                        card.with_min_y(art.bottom() + 4.0).shrink2(vec2(4.0, 0.0)),
                        font_semibold(ui.ctx(), 13.0),
                        palette.on_surface,
                        Align2::CENTER_TOP,
                        2,
                    );
                    if response.clicked() {
                        match artist {
                            HomeArtist::Following(profile) => {
                                actions.open_artist_detail = Some(profile.clone())
                            }
                            HomeArtist::Pick(name) => {
                                let url = matching_tracks()
                                    .next()
                                    .map_or("", |track| track.permalink_url.as_str());
                                actions.open_artist_by_name =
                                    Some((name.to_owned(), url.to_owned()));
                            }
                        }
                    }
                }
            });
        });
    repaint
}

#[allow(clippy::too_many_arguments)]
fn render_home_single_tracks_grid(
    ui: &mut egui::Ui,
    tracks: &[&Track],
    active_track_id: Option<u64>,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    queue_open: bool,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    row_drag: &mut Option<crate::ui::row_drag::RowDrag>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let list_id = Id::new("m3e_home_singles_drag");
    let avail_w = ui.available_width().max(240.0);
    let two_cols = avail_w >= 640.0 && tracks.len() > 1;
    let gap = 12.0;
    let step = if two_cols { 2 } else { 1 };

    for pair_start in (0..tracks.len()).step_by(step) {
        let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, 54.0), Sense::hover());
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        let cells: [Option<Rect>; 2] = if two_cols {
            let (l, r) = split_two_column_row(row_rect, gap);
            [Some(l), Some(r)]
        } else {
            [Some(row_rect), None]
        };

        for (col, maybe_cell) in cells.into_iter().enumerate() {
            let Some(cell_rect) = maybe_cell else {
                continue;
            };
            let idx = pair_start + col;
            if idx >= tracks.len() {
                break;
            }
            let track = tracks[idx];
            crate::ui::classic::queue::child_no_advance(
                ui,
                UiBuilder::new()
                    .id_salt(("m3e_home_single_cell", idx, track.id))
                    .max_rect(cell_rect),
                |ui| {
                    ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                    if queue_open {
                        crate::ui::row_drag::grip_rect(
                            ui, row_drag, list_id, idx, track, cell_rect,
                        );
                    }
                    let resp = ui
                        .interact(
                            cell_rect,
                            ui.id().with(("m3e_home_single_click", idx, track.id)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let is_active = active_track_id == Some(track.id);
                    let bg = if is_active {
                        palette.secondary_container
                    } else if resp.hovered() {
                        unorm_tint(palette.on_surface, 0.08)
                    } else {
                        unorm_tint(palette.surface_container, 0.65)
                    };
                    ui.painter()
                        .rect_filled(cell_rect, CornerRadius::same(14), bg);

                    let thumb_rect = Rect::from_center_size(
                        pos2(cell_rect.left() + 26.0, cell_rect.center().y),
                        vec2(38.0, 38.0),
                    );
                    paint_simple_thumb(
                        ui,
                        thumb_rect,
                        track.artwork_url.as_deref(),
                        artwork,
                        palette,
                    );

                    let dur_color = if is_active {
                        palette.on_secondary_container
                    } else {
                        palette.on_surface_variant
                    };
                    let dur_g = ui.painter().layout_no_wrap(
                        format_duration_ms(track.duration_ms),
                        controls::font_mono_bold(ui.ctx(), 11.0),
                        dur_color,
                    );
                    let dur_x =
                        (cell_rect.right() - 12.0 - dur_g.size().x).max(thumb_rect.right() + 24.0);
                    ui.painter().galley(
                        pos2(dur_x, cell_rect.center().y - dur_g.size().y * 0.5),
                        dur_g,
                        dur_color,
                    );

                    let text_rect = Rect::from_min_max(
                        pos2(thumb_rect.right() + 10.0, cell_rect.top() + 7.0),
                        pos2(
                            (dur_x - 8.0).max(thumb_rect.right() + 20.0),
                            cell_rect.bottom() - 7.0,
                        ),
                    );
                    let mut artist_clicked = false;
                    crate::ui::classic::queue::child_no_advance(
                        ui,
                        UiBuilder::new()
                            .id_salt(("m3e_home_single_txt", idx, track.id))
                            .max_rect(text_rect)
                            .layout(Layout::top_down(Align::LEFT)),
                        |ui| {
                            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .font(font_semibold(ui.ctx(), 13.0))
                                        .color(if is_active {
                                            palette.on_secondary_container
                                        } else {
                                            palette.on_surface
                                        }),
                                )
                                .truncate()
                                .selectable(false),
                            );
                            let link_col = palette.primary;
                            let art_hovered = ui.rect_contains_pointer(text_rect);
                            let art_col = if art_hovered || is_active {
                                link_col
                            } else {
                                dur_color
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
                                actions.open_artist_by_name =
                                    Some((track.artist.clone(), track.permalink_url.clone()));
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
                        liked_ids,
                        downloads,
                        actions,
                        open_external_url,
                    );
                    if resp.clicked() && !artist_clicked && !menu_active {
                        let queue = tracks.iter().copied().cloned().collect();
                        actions.set_queue_and_play = Some((queue, idx));
                    }
                },
            );
        }
        ui.add_space(6.0);
    }
    if queue_open {
        crate::ui::row_drag::carry(
            ui,
            row_drag,
            list_id,
            &m3e_drag_theme(theme, palette, is_dark),
            artwork,
        );
    }
}

pub(super) fn render_m3e_shelf_header(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    theme: &crate::ui::classic::theme::BongTheme,
    title: &str,
    shelf_id: &str,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(font_display_tall(ui.ctx(), 19.0))
                .color(palette.on_surface),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            shelf::render_shelf_steppers(ui, theme, shelf_id);
        });
    });
}

fn shelf_hover_morph_shape(shelf_salt: &str, row_idx: usize, seed: u64) -> M3eShapeKind {
    let salt_hash = shelf_salt.bytes().fold(seed, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(u64::from(b))
    });
    shapes::seeded_official_shape(salt_hash, row_idx)
}

struct ShelfCardOutput {
    art_resp: egui::Response,
    text_resp: egui::Response,
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_shelf_card(
    ui: &mut egui::Ui,
    salt_tag: &str,
    item_id: u64,
    idx: usize,
    tile_key: u64,
    artwork_url: Option<&str>,
    fallback_icon: IconKey,
    title: &str,
    subtitle: &str,
    card_w: f32,
    row_h: f32,
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    hover_target: M3eShapeKind,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
) -> (bool, Option<ShelfCardOutput>) {
    let mut needs_repaint = false;
    let mut card_out = None;
    ui.allocate_ui_with_layout(vec2(card_w, row_h), Layout::top_down(Align::LEFT), |ui| {
        ui.set_min_size(vec2(card_w, row_h));
        ui.set_max_size(vec2(card_w, row_h));
        let cell_rect = ui.max_rect();
        if !ui.is_rect_visible(cell_rect) {
            return;
        }
        ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));

        let art_dim = (card_w - 10.0).max(40.0);
        let art_rect = Rect::from_min_size(
            pos2(cell_rect.left() + 5.0, cell_rect.top() + 5.0),
            Vec2::splat(art_dim),
        );
        let text_rect = Rect::from_min_max(
            pos2(cell_rect.left() + 4.0, art_rect.bottom() + 6.0),
            pos2(cell_rect.right() - 4.0, cell_rect.bottom()),
        );

        let art_resp = ui
            .interact(
                art_rect,
                ui.id().with((salt_tag, "art", item_id, idx)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let text_resp = ui
            .interact(
                text_rect,
                ui.id().with((salt_tag, "txt", item_id, idx)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let st = hover_tiles.entry(tile_key).or_default();
        needs_repaint |= st.step(art_resp.hovered(), motion, dt);

        let tex_id = artwork_url.and_then(|u| artwork.get_or_request(ui.ctx(), u));
        paint_hover_morph_tile(
            ui.painter(),
            art_rect,
            M3eShapeKind::Squircle,
            hover_target,
            st.hover_spring.value,
            tex_id,
            palette.secondary_container,
            palette,
        );
        if tex_id.is_none() && st.hover_spring.value < 0.2 {
            vector::paint_icon(
                ui.painter(),
                fallback_icon,
                art_rect.center(),
                22.0,
                palette.on_secondary_container,
            );
        }

        ui.scope_builder(
            UiBuilder::new()
                .id_salt((salt_tag, "cap", item_id, idx))
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.set_max_width(text_rect.width());
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(font_semibold(ui.ctx(), 13.0))
                            .color(palette.on_surface),
                    )
                    .truncate()
                    .selectable(false),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(subtitle)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(palette.on_surface_variant),
                    )
                    .truncate()
                    .selectable(false),
                );
            },
        );
        card_out = Some(ShelfCardOutput {
            art_resp,
            text_resp,
        });
    });
    (needs_repaint, card_out)
}

const FEATURED_CARD_W: f32 = 288.0;

#[allow(clippy::too_many_arguments)]
fn render_featured_playlist(
    ui: &mut Ui,
    playlist: &PlaylistSummary,
    hover_target: M3eShapeKind,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    dt: f32,
    state: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let (card, body) = ui.allocate_exact_size(vec2(FEATURED_CARD_W, 128.0), Sense::click());
    if !ui.is_rect_visible(card) {
        return false;
    }
    let body = body.on_hover_cursor(CursorIcon::PointingHand);
    let art = Rect::from_min_size(card.min + vec2(14.0, 14.0), Vec2::splat(100.0));
    let art_play = ui
        .interact(art, body.id.with("art"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let text_left = art.right() + 14.0;
    let pill = Rect::from_min_size(pos2(text_left, card.bottom() - 40.0), vec2(58.0, 28.0));
    let pill_play = ui
        .interact(pill, body.id.with("pill"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let art_state = state
        .entry(Id::new(("featured_art", body.id, playlist.id)).value())
        .or_default();
    let repaint = art_state.step(art_play.hovered(), motion, dt);
    let card_alpha = if ui.rect_contains_pointer(card) {
        0.08
    } else {
        m3e_state_layer_alpha(&body)
    };
    let painter = ui.painter().with_clip_rect(card);
    painter.rect_filled(
        card,
        CornerRadius::same(28),
        mix_rgb(palette.surface_container, palette.on_surface, card_alpha),
    );
    let tex = playlist
        .artwork_url
        .as_deref()
        .and_then(|url| artwork.get_or_request(ui.ctx(), url));
    paint_hover_morph_tile(
        &painter,
        art,
        M3eShapeKind::Squircle,
        hover_target,
        art_state.hover_spring.value,
        tex,
        palette.secondary_container,
        palette,
    );
    if tex.is_none() && art_state.hover_spring.value < 0.2 {
        vector::paint_icon(
            &painter,
            IconKey::Library,
            art.center(),
            26.0,
            palette.on_secondary_container,
        );
    }
    let text_w = card.right() - 12.0 - text_left;
    let title = Rect::from_min_size(pos2(text_left, card.top() + 12.0), vec2(text_w, 38.0));
    let subtitle = Rect::from_min_size(pos2(text_left, title.bottom() + 2.0), vec2(text_w, 18.0));
    paint_shelf_label(
        ui,
        &playlist.title,
        title,
        font_semibold(ui.ctx(), 14.0),
        palette.on_surface,
        Align2::LEFT_CENTER,
        2,
    );
    let creator = format!("{} · {}", playlist.track_count, playlist.creator);
    paint_shelf_label(
        ui,
        &creator,
        subtitle,
        font_body(ui.ctx(), 11.5),
        palette.on_surface_variant,
        Align2::LEFT_CENTER,
        1,
    );
    painter.rect_filled(
        pill,
        CornerRadius::same(14),
        mix_rgb(
            palette.primary_container,
            palette.on_primary_container,
            m3e_state_layer_alpha(&pill_play),
        ),
    );
    vector::paint_icon(
        &painter,
        IconKey::Play,
        pill.center(),
        16.0,
        palette.on_primary_container,
    );
    if art_play.clicked() || pill_play.clicked() {
        actions.play_playlist = Some(playlist.clone());
    } else if body.clicked() {
        actions.open_playlist_detail = Some(playlist.clone());
    }
    repaint
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_playlist_shelf(
    ui: &mut egui::Ui,
    shelf_id: &str,
    theme: &crate::ui::classic::theme::BongTheme,
    playlists: &[PlaylistSummary],
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    decor_seed: u64,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    featured: bool,
) -> bool {
    let mut needs_repaint = false;
    let card_w = if featured {
        FEATURED_CARD_W
    } else {
        SHELF_CARD_W
    };
    let gap = SHELF_CARD_GAP;
    let row_h = SHELF_CARD_H;

    SmoothShelf::new(shelf_id, theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, pl) in playlists.iter().take(24).enumerate() {
                    let shape = shelf_hover_morph_shape(shelf_id, idx, decor_seed);
                    if featured {
                        needs_repaint |= render_featured_playlist(
                            ui,
                            pl,
                            shape,
                            palette,
                            motion,
                            dt,
                            hover_tiles,
                            artwork,
                            actions,
                        );
                        continue;
                    }
                    let (rep, out_opt) = render_m3e_shelf_card(
                        ui,
                        "m3e_home_pl",
                        pl.id,
                        idx,
                        pl.id ^ 0x5A5A,
                        pl.artwork_url.as_deref(),
                        IconKey::Library,
                        &pl.title,
                        &pl.creator,
                        card_w,
                        row_h,
                        palette,
                        motion,
                        dt,
                        shape,
                        hover_tiles,
                        artwork,
                    );
                    needs_repaint |= rep;
                    if let Some(card_out) = out_opt {
                        if card_out.art_resp.clicked() {
                            actions.play_playlist = Some(pl.clone());
                        } else if card_out.text_resp.clicked() {
                            actions.open_playlist_detail = Some(pl.clone());
                        }
                    }
                }
            });
        });
    needs_repaint
}
