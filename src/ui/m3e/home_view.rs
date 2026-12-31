//! Home hero and discovery shelves.

use std::collections::HashMap;

use bong::config::{AppLanguage, M3eMotionPreset};
use bong::models::{ArtistSummary, PlayHistoryEntry, PlaylistSummary, Track};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText,
    Sense, Ui, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::shelf::{self, SmoothShelf};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts::font_display_tall;
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::state::{AccountUiState, HomeFeedState, ViewsActions};

use super::color::M3ePalette;
use super::controls::{self, corner_u8, m3e_state_layer_alpha};
use super::motion::{FAST_EFFECTS, FAST_SPATIAL, Spring1D};
use super::shapes::{self, HoverMorphTileState, M3eShapeKind};
use super::shell::{
    DiscoveryTrackTile, DiscoveryTrackUi, SHELF_CARD_GAP, font_body, font_display_round,
    font_semibold, m3e_page_content_margin, m3e_page_scroll, paint_shelf_label,
};

#[derive(Default)]
pub(super) struct HomeRenderCache {
    mixed_shelves: Vec<HomeMixedShelf>,
    recent: Vec<(PlayHistoryEntry, Track)>,
}

pub(super) struct HomeHover<'a> {
    tiles: &'a mut HashMap<u64, HoverMorphTileState>,
    motion: M3eMotionPreset,
    dt: f32,
    repaint: bool,
}

impl HomeHover<'_> {
    fn morph(&mut self, key: Id, hovered: bool) -> f32 {
        let tile = self.tiles.entry(key.value()).or_default();
        self.repaint |= tile.step(hovered, self.motion, self.dt);
        tile.hover_spring.value.clamp(0.0, 1.0)
    }

    pub(super) fn track(&mut self, key: Id, hovered: bool) -> f32 {
        let spring = &mut self.tiles.entry(key.value()).or_default().hover_spring;
        spring.set_spec(FAST_EFFECTS);
        spring.set_target(if hovered { 1.0 } else { 0.0 });
        self.repaint |= spring.step(self.dt);
        spring.value.clamp(0.0, 1.0)
    }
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
fn render_m3e_mixed_selection(
    ui: &mut egui::Ui,
    since: Option<f64>,
    arrive_idx: usize,
    shelf: &bong::models::MixedSelection,
    cached: &HomeMixedShelf,
    palette: &M3ePalette,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    hover: &mut HomeHover<'_>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            render_m3e_shelf_header(ui, palette, &classic.theme, &cached.title, &cached.id);
            SmoothShelf::new(&cached.id, &classic.theme)
                .card_stride(PLAYLIST_ART_SIZE + SHELF_CARD_GAP)
                .reset(reset_scroll)
                .drag_scroll(!queue_open)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SHELF_CARD_GAP;
                        let decor_seed = classic.appearance.m3e.block_decor_seed;
                        let shape_seed = cached.id.bytes().fold(decor_seed, |acc, byte| {
                            acc.wrapping_mul(31).wrapping_add(u64::from(byte))
                        });
                        for (index, playlist) in shelf.playlists.iter().take(24).enumerate() {
                            render_artwork_first_playlist(
                                ui,
                                playlist,
                                palette,
                                shapes::seeded_official_shape(shape_seed, index),
                                hover,
                                artwork,
                                actions,
                            );
                        }
                    });
                });
        });
    });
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
    let mut hover = HomeHover {
        tiles: hover_tiles,
        motion,
        dt,
        repaint: false,
    };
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
    cache.mixed_shelves.truncate(mixed_shelves.clone().count());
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
    let mixed_shelves = mixed_shelves.filter(|(_, shelf)| {
        let title = shelf.title.trim();
        cache.recent.is_empty()
            || !(title.eq_ignore_ascii_case("Recently Played")
                || title == i18n::tr(lang, "Nghe gần đây", "Recently Played"))
    });

    let since = crate::ui::arrive::group(ui, "m3e_home_group");
    m3e_page_scroll(
        ui,
        "m3e_home_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
            m3e_page_content_margin(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 26.0;

                // Expressive M3E Home Hero (`primary_container` tonal depth, unboxed metadata,
                // DisplayRound greeting, time-of-day emblem, 2.5D morph preview, and `primary` Shuffle CTA).
                crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                    Frame::new()
                        .fill(palette.primary_container)
                        .corner_radius(card_r)
                        .inner_margin(Margin::symmetric(24, 16))
                        .show(ui, |ui| {
                            let hero_w = ui.available_width().max(280.0);
                            ui.set_width(hero_w);
                            let hero_content_h = 100.0_f32;
                            let inner_start = ui.cursor().min;
                            let hero_card_rect = Rect::from_min_size(
                                inner_start - vec2(24.0, 16.0),
                                vec2(hero_w + 48.0, hero_content_h + 32.0),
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
                                    hover.repaint |= shuffle_hover.step(dt);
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

                let featured = mixed_shelves
                    .clone()
                    .find(|(_, shelf)| !is_signed_in || is_personalized(shelf));
                let render_featured = |ui: &mut Ui,
                                       index,
                                       hover: &mut HomeHover<'_>,
                                       artwork: &mut ArtworkCache,
                                       actions: &mut ViewsActions| {
                    if let Some((s_idx, shelf)) = featured {
                        render_m3e_mixed_selection(
                            ui,
                            since,
                            index,
                            shelf,
                            &cache.mixed_shelves[s_idx],
                            palette,
                            classic,
                            queue_open,
                            reset_scroll,
                            hover,
                            artwork,
                            actions,
                        );
                    }
                    usize::from(featured.is_some())
                };

                if is_signed_in {
                    arrive_idx += render_featured(ui, arrive_idx, &mut hover, input.artwork, actions);
                }

                if !cache.recent.is_empty() {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.y = 10.0;
                            render_recent(
                                ui,
                                &cache.recent,
                                palette,
                                lang,
                                classic,
                                is_dark,
                                queue_open,
                                &mut hover,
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
                            ui.spacing_mut().item_spacing.y = 10.0;
                            render_quick_picks(
                                ui,
                                palette,
                                lang,
                                classic,
                                is_dark,
                                queue_open,
                                reset_scroll,
                                &mut hover,
                                input,
                                actions,
                                open_external_url,
                            );
                        });
                    });
                    arrive_idx += 1;
                }

                if !is_signed_in {
                    arrive_idx += render_featured(ui, arrive_idx, &mut hover, input.artwork, actions);
                }

                if let Some(artists) = home_artists(input.account, input.home_feed) {
                    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.y = 10.0;
                            render_artists(
                                ui,
                                artists,
                                &input.home_feed.quick_picks,
                                palette,
                                lang,
                                classic,
                                queue_open,
                                reset_scroll,
                                &mut hover,
                                input.artwork,
                                actions,
                            );
                        });
                    });
                    arrive_idx += 1;
                }

                for (s_idx, shelf) in
                    mixed_shelves.filter(|(index, _)| Some(*index) != featured.map(|(i, _)| i))
                {
                    render_m3e_mixed_selection(
                        ui,
                        since,
                        arrive_idx,
                        shelf,
                        &cache.mixed_shelves[s_idx],
                        palette,
                        classic,
                        queue_open,
                        reset_scroll,
                        &mut hover,
                        input.artwork,
                        actions,
                    );
                    arrive_idx += 1;
                }

                if arrive_idx == 1 {
                    ui.label(
                        RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                            .font(font_body(ui.ctx(), 14.0))
                            .color(palette.on_surface_variant),
                    );
                }
            });
        },
    );
    (hover.repaint, coarse_clock)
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
    hover: &mut HomeHover<'_>,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    ui.label(
        RichText::new(i18n::tr(lang, "Nghe gần đây", "Recently Played"))
            .font(font_display_tall(ui.ctx(), 19.0))
            .color(palette.on_surface),
    );
    let width = ui.available_width();
    let columns = (((width + COMPACT_GAP) / 226.0).floor() as usize).clamp(2, 4);
    let tile_w = (width - COMPACT_GAP * (columns - 1) as f32) / columns as f32;
    let size = vec2(tile_w, 56.0);
    let stride = size + Vec2::splat(COMPACT_GAP);
    let height = stride.y * recent.len().div_ceil(columns) as f32 - COMPACT_GAP;
    let (grid, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let list = Id::new((RECENT_SHELF, "drag"));
    let mut rows = DiscoveryTrackUi::new(palette, lang, queue_open, input, actions, open_external_url)
        .with_home_hover(hover, if is_dark { 0.13 } else { 0.08 });
    for (index, (entry, track)) in recent.iter().enumerate() {
        let offset = vec2((index % columns) as f32, (index / columns) as f32) * stride;
        let rect = Rect::from_min_size(grid.min + offset, size);
        let tile = DiscoveryTrackTile::recent(rect, palette, is_dark);
        if rows.tile(ui, list, index, track, tile) {
            rows.actions.play_history_entry = Some(entry.clone());
        }
    }
    rows.carry(ui, list, classic, is_dark);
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
    hover: &mut HomeHover<'_>,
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
    let column_w = 324.0;
    let list = Id::new((QUICK_PICKS_SHELF, "drag"));
    let tracks = &input.home_feed.quick_picks;
    let mut rows = DiscoveryTrackUi::new(palette, lang, queue_open, input, actions, open_external_url)
        .with_home_hover(hover, 0.09);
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
                    let mut tile = DiscoveryTrackTile::compact(rect, 42.0, true, palette);
                    tile.hover_only = true;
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
    hover: &mut HomeHover<'_>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    render_m3e_shelf_header(
        ui,
        palette,
        &classic.theme,
        i18n::tr(lang, "Nghệ sĩ nổi bật", "Featured Artists"),
        ARTISTS_SHELF,
    );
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
                        ui.allocate_exact_size(vec2(126.0, 150.0), Sense::click());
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
                    let t = hover.morph(Id::new((ARTISTS_SHELF, name)), response.hovered());
                    let art = Rect::from_center_size(
                        pos2(card.center().x, card.top() + 56.0),
                        Vec2::splat(112.0 * (1.0 + 0.03 * t)),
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
                            0.68 * t,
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
                            CornerRadius::same(56),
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
                        mix_rgb(palette.on_surface, palette.primary, 0.65 * t),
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

const PLAYLIST_ART_SIZE: f32 = 176.0;

fn render_artwork_first_playlist(
    ui: &mut Ui,
    playlist: &PlaylistSummary,
    palette: &M3ePalette,
    target: M3eShapeKind,
    hover: &mut HomeHover<'_>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) {
    let (card, response) = ui.allocate_exact_size(
        vec2(PLAYLIST_ART_SIZE, PLAYLIST_ART_SIZE + 44.0),
        Sense::hover(),
    );
    if !ui.is_rect_visible(card) {
        return;
    }
    let art = Rect::from_min_size(card.min, Vec2::splat(PLAYLIST_ART_SIZE));
    let art_play = ui
        .interact(art, response.id.with("art"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let caption = card.with_min_y(art.bottom() + 6.0);
    let detail = ui
        .interact(caption, response.id.with("caption"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let tex = playlist
        .artwork_url
        .as_deref()
        .and_then(|url| artwork.get_or_request(ui.ctx(), url));
    let t = hover.morph(
        response.id.with(playlist.id),
        ui.rect_contains_pointer(card),
    );
    if t > 0.002 {
        let shape =
            shapes::morph_shapes(shapes::hover_rest_rounded_rect_polygon(), target.polygon(), t);
        let scaled_art = Rect::from_center_size(art.center(), art.size() * (1.0 + 0.025 * t));
        shapes::paint_morphed_artwork(
            ui.painter(),
            scaled_art,
            &shape,
            tex,
            palette.secondary_container,
            Color32::WHITE,
        );
    } else {
        shapes::paint_rounded_artwork(
            ui.painter(),
            art,
            CornerRadius::same(18),
            tex,
            palette.secondary_container,
            Color32::WHITE,
        );
    }
    if tex.is_none() {
        vector::paint_icon(
            ui.painter(),
            IconKey::Library,
            art.center(),
            26.0,
            palette.on_secondary_container,
        );
    }
    let title = caption.with_max_y(caption.top() + 19.0);
    paint_shelf_label(
        ui,
        &playlist.title,
        title,
        font_semibold(ui.ctx(), 14.0),
        mix_rgb(palette.on_surface, palette.primary, 0.35 * t),
        Align2::LEFT_CENTER,
        1,
    );
    paint_shelf_label(
        ui,
        &playlist.creator,
        caption.with_min_y(title.bottom()),
        font_body(ui.ctx(), 11.5),
        palette.on_surface_variant,
        Align2::LEFT_TOP,
        1,
    );

    if t > 0.002 {
        let center = art.right_bottom() - Vec2::splat(28.0);
        let size = 20.0 * egui::lerp(0.72..=1.0, t);
        let button_hovered = ui
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pos| pos.distance(center) <= 20.0);
        let fill = mix_rgb(
            palette.primary,
            palette.on_primary,
            if button_hovered { 0.08 } else { 0.0 },
        );
        ui.painter().circle_filled(center, size, unorm_tint(fill, t));
        vector::paint_icon(
            ui.painter(),
            IconKey::Play,
            center,
            size,
            unorm_tint(palette.on_primary, t),
        );
    }
    if art_play.clicked() {
        actions.play_playlist = Some(playlist.clone());
    } else if detail.clicked() {
        actions.open_playlist_detail = Some(playlist.clone());
    }
}
