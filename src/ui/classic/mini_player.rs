//! Compact Always-On-Top Mini Player view (`364 x 116` logical px) rendered inside the
//! existing single D3D11 window with zero Kawarp shader overhead and strict D3D11 UNORM colors.

use std::collections::HashSet;
use std::time::Instant;

use bong::audio::AudioState;
use bong::config::{M3eConfig, PlayerSurfaceBgMode};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, PointerButton, Pos2, Rect, RichText,
    Sense, Stroke, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::player_bar::step_seek_interaction;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    frame_download_status, paint_artwork_thumb_at, paint_download_status_badge,
};
use crate::ui::color::{unorm_black, unorm_ink, unorm_tint};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::decor_system::{bg_mode_short_label, paint_album_art_tonal_backdrop};
use crate::ui::m3e::shapes;
use crate::ui::seek_wheel::SeekWheel;
use crate::ui::state::{
    PlayerBarActions, SeekLatchState, TrackDownloadStatus, WindowActions, format_duration_ms,
};

pub const MINI_PLAYER_W: f32 = 364.0;
pub const MINI_PLAYER_H: f32 = 116.0;
pub const MINI_OUTER_RADIUS_PX: u8 = 24;
pub const MINI_ART_PAD_PX: f32 = 8.0;
pub const MINI_ART_RADIUS_PX: u8 = 16;
pub const MINI_SEEK_INSET_X: f32 = 16.0;
pub const MINI_SEEK_BOTTOM_LIFT: f32 = 9.0;

/// Optional M3E 3-mode background context for Mini Player (`Theme` / `AppBackdrop` / `AlbumArtTonal`).
pub struct MiniPlayerBgOpts<'a> {
    pub m3e_cfg: &'a mut M3eConfig,
    pub app_palette: &'a M3ePalette,
    pub album_palette: Option<&'a M3ePalette>,
    pub is_dark: bool,
    pub config_changed: &'a mut bool,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_mini_player(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    latch: &mut SeekLatchState,
    seek_wheel: Option<&mut SeekWheel>,
    now: Instant,
) -> (PlayerBarActions, WindowActions) {
    render_mini_player_with_bg(
        ctx, theme, state, liked_ids, artwork, latch, seek_wheel, now, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_mini_player_with_bg(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    latch: &mut SeekLatchState,
    seek_wheel: Option<&mut SeekWheel>,
    now: Instant,
    mut bg_opts: Option<MiniPlayerBgOpts<'_>>,
) -> (PlayerBarActions, WindowActions) {
    let mut player_actions = PlayerBarActions::default();
    let mut win_actions = WindowActions::default();

    let display_track = state.active_track.as_ref().or(state.loading_track.as_ref());
    let has_track = state.active_track.is_some();
    let hover_pill = unorm_ink(theme.is_light, 0.09);

    let bg_mode = bg_opts
        .as_ref()
        .map(|o| o.m3e_cfg.mini_player_bg_mode)
        .unwrap_or(PlayerSurfaceBgMode::Theme);
    let mut effective_theme = *theme;
    if let Some(ref opts) = bg_opts {
        if bg_mode == PlayerSurfaceBgMode::AlbumArtTonal {
            let art_pal = opts.album_palette.unwrap_or(opts.app_palette);
            effective_theme.is_light = !opts.is_dark;
            effective_theme.surface = art_pal.surface_container_low;
            effective_theme.surface_container = art_pal.surface_container;
            effective_theme.on_surface = art_pal.on_surface;
            effective_theme.on_surface_variant = art_pal.on_surface_variant;
            effective_theme.primary = art_pal.primary;
            effective_theme.on_primary = art_pal.on_primary;
        }
    }
    let theme = &effective_theme;

    egui::CentralPanel::default()
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            let card_rect = ui.max_rect();
            let card_rounding = CornerRadius::same(MINI_OUTER_RADIUS_PX);
            if let Some(ref opts) = bg_opts {
                let bg_painter = ui.painter().with_clip_rect(card_rect);
                match bg_mode {
                    PlayerSurfaceBgMode::Theme => {
                        let fill = if opts.is_dark {
                            opts.app_palette.surface_container
                        } else {
                            opts.app_palette.surface_container_low
                        };
                        bg_painter.rect_filled(card_rect, card_rounding, fill);
                    }
                    PlayerSurfaceBgMode::AppBackdrop => {
                        bg_painter.rect_filled(card_rect, card_rounding, opts.app_palette.bg_base);
                        shapes::paint_m3e_backdrop(
                            &bg_painter,
                            card_rect,
                            opts.app_palette,
                            opts.m3e_cfg.backdrop_preset,
                            opts.m3e_cfg.backdrop_dash_mode,
                            opts.m3e_cfg.backdrop_seed,
                        );
                        bg_painter.rect_filled(
                            card_rect,
                            card_rounding,
                            unorm_tint(
                                opts.app_palette.surface_container_low,
                                if opts.is_dark { 0.42 } else { 0.36 },
                            ),
                        );
                    }
                    PlayerSurfaceBgMode::AlbumArtTonal => {
                        let art_pal = opts.album_palette.unwrap_or(opts.app_palette);
                        paint_album_art_tonal_backdrop(
                            &bg_painter,
                            card_rect,
                            card_rounding,
                            art_pal,
                            opts.is_dark,
                            true,
                        );
                    }
                }
            } else {
                let base_fill = if theme.is_light {
                    theme.surface
                } else {
                    theme.surface_container
                };
                ui.painter().rect_filled(card_rect, card_rounding, base_fill);
                ui.painter().rect_filled(
                    card_rect,
                    card_rounding,
                    unorm_tint(theme.primary, if theme.is_light { 0.03 } else { 0.05 }),
                );
            }

            // Registered before inner controls so clicking/dragging empty card space moves the window,
            // while buttons, artwork, and the bottom seekbar keep priority hit-testing.
            let bg_drag = ui.interact(
                card_rect,
                ui.make_persistent_id("bong_mini_bg_drag"),
                Sense::drag(),
            );
            if bg_drag.drag_started_by(PointerButton::Primary) {
                win_actions.start_drag = true;
            }
            if let Some(opts) = bg_opts.as_mut() {
                let lang = theme.lang;
                bg_drag.context_menu(|ui| {
                    for mode in PlayerSurfaceBgMode::ALL {
                        let selected = opts.m3e_cfg.mini_player_bg_mode == mode;
                        if ui
                            .selectable_label(selected, bg_mode_short_label(lang, mode))
                            .clicked()
                        {
                            if opts.m3e_cfg.mini_player_bg_mode != mode {
                                opts.m3e_cfg.mini_player_bg_mode = mode;
                                *opts.config_changed = true;
                            }
                            ui.close_menu();
                        }
                    }
                });
            }

            // Left: 80 x 80 concentric rounded artwork (`24 - 8 = 16px` radius).
            let art_dim = 80.0_f32;
            let art_rect = Rect::from_min_size(
                pos2(card_rect.left() + MINI_ART_PAD_PX, card_rect.top() + MINI_ART_PAD_PX),
                vec2(art_dim, art_dim),
            );
            let art_rounding = CornerRadius::same(MINI_ART_RADIUS_PX);
            paint_artwork_thumb_at(
                ui,
                artwork,
                display_track.and_then(|t| t.artwork_url.as_deref()),
                display_track.and_then(|t| t.title.chars().next()),
                art_rect,
                art_rounding,
                theme,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            let art_resp = ui.interact(
                art_rect,
                ui.make_persistent_id("bong_mini_art_btn"),
                Sense::click_and_drag(),
            );
            if art_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                ui.painter()
                    .rect_filled(art_rect, art_rounding, unorm_black(0.38));
                if has_track {
                    if state.is_playing {
                        icons::paint_pause_bars(ui.painter(), art_rect.center(), 9.0, Color32::WHITE);
                    } else {
                        icons::paint_play_triangle(
                            ui.painter(),
                            art_rect.center(),
                            9.5,
                            Color32::WHITE,
                        );
                    }
                } else {
                    icons::paint_restore_window_icon(
                        ui.painter(),
                        art_rect.center(),
                        18.0,
                        Color32::WHITE,
                    );
                }
            }
            let art_tip = if has_track {
                if state.is_playing {
                    theme.tr("Tạm dừng", "Pause")
                } else {
                    theme.tr("Phát", "Play")
                }
            } else {
                theme.tr("Mở lại cửa sổ đầy đủ", "Restore full window")
            };
            if art_resp.on_hover_text(art_tip).clicked() {
                if has_track {
                    player_actions.toggle_pause = true;
                } else {
                    win_actions.toggle_mini_player = true;
                }
            }

            // Right column: Top metadata + 3 corner buttons, Middle transport + badge + time.
            let right_left = art_rect.right() + 12.0;
            let right_right = (card_rect.right() - 10.0).max(right_left + 120.0);
            let top_row_rect = Rect::from_min_max(
                pos2(right_left, card_rect.top() + 10.0),
                pos2(right_right, card_rect.top() + 48.0),
            );
            let bg_btn_w = if bg_opts.is_some() { 26.0 } else { 0.0 };
            let corner_w = if state.active_track.is_some() {
                80.0 + bg_btn_w
            } else {
                54.0 + bg_btn_w
            };
            let text_rect = Rect::from_min_max(
                top_row_rect.min,
                pos2(
                    (top_row_rect.right() - corner_w - 6.0).max(top_row_rect.left() + 40.0),
                    top_row_rect.bottom(),
                ),
            );
            let corner_rect = Rect::from_min_max(
                pos2(text_rect.right() + 6.0, top_row_rect.top()),
                top_row_rect.max,
            );

            let (title_str, title_col, artist_str) = match display_track {
                Some(tr) => (tr.title.as_str(), theme.on_surface, tr.artist.as_str()),
                None => (
                    theme.tr("Chưa phát bài nào", "Nothing playing"),
                    theme.on_surface_variant,
                    theme.tr("Mở Bông để chọn nhạc", "Open Bông to pick music"),
                ),
            };
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(text_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.set_max_width(text_rect.width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(title_str)
                                .font(theme.semibold(13.5))
                                .color(title_col),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(artist_str)
                                .font(theme.regular(11.5))
                                .color(theme.byline_color()),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );

            // Corner actions (laid out right-to-left: Close, Restore, Heart).
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(corner_rect)
                    .layout(Layout::right_to_left(Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let close_tip = theme.tr("Thoát Bông", "Exit Bông");
                    if mini_icon_button(
                        ui,
                        theme,
                        "bong_mini_close_btn",
                        vec2(24.0, 24.0),
                        hover_pill,
                        close_tip,
                        |p, c, hov| {
                            let fg = if hov {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_close_icon(p, c, 13.0, fg);
                        },
                    )
                    .clicked()
                    {
                        win_actions.close = true;
                    }

                    if mini_icon_button(
                        ui,
                        theme,
                        "bong_mini_restore_btn",
                        vec2(24.0, 24.0),
                        hover_pill,
                        theme.tr("Mở lại cửa sổ đầy đủ", "Restore full window"),
                        |p, c, hov| {
                            let fg = if hov {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_restore_window_icon(p, c, 14.0, fg);
                        },
                    )
                    .clicked()
                    {
                        win_actions.toggle_mini_player = true;
                    }

                    if let Some(ref track) = state.active_track {
                        let is_liked = liked_ids.contains(&track.id);
                        let pill_idx = ui.painter().add(egui::Shape::Noop);
                        let (heart_act, heart_resp) = icons::borderless_heart_button(
                            ui,
                            ("bong_mini_heart", track.id),
                            is_liked,
                            vec2(24.0, 24.0),
                            15.0,
                            theme,
                        );
                        if heart_resp.hovered() {
                            ui.painter().set(
                                pill_idx,
                                egui::Shape::rect_filled(
                                    heart_resp.rect,
                                    CornerRadius::same(12),
                                    hover_pill,
                                ),
                            );
                        }
                        if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                            player_actions.toggle_like_track = Some(track.clone());
                        }
                    }

                    if let Some(opts) = bg_opts.as_mut() {
                        let cur_mode = opts.m3e_cfg.mini_player_bg_mode;
                        let tip = format!(
                            "{}: {}",
                            theme.tr("Nền", "BG"),
                            bg_mode_short_label(theme.lang, cur_mode)
                        );
                        if mini_icon_button(
                            ui,
                            theme,
                            "bong_mini_bg_mode_btn",
                            vec2(24.0, 24.0),
                            hover_pill,
                            &tip,
                            |p, c, hov| {
                                let fg = if hov {
                                    theme.on_surface
                                } else {
                                    theme.on_surface_variant
                                };
                                let ring_col = match cur_mode {
                                    PlayerSurfaceBgMode::Theme => fg,
                                    PlayerSurfaceBgMode::AppBackdrop
                                    | PlayerSurfaceBgMode::AlbumArtTonal => {
                                        if theme.is_light {
                                            Color32::from_rgb(196, 48, 56)
                                        } else {
                                            Color32::from_rgb(235, 87, 87)
                                        }
                                    }
                                };
                                p.circle_stroke(c, 5.5, Stroke::new(1.3_f32, fg));
                                p.circle_filled(c, 2.3, ring_col);
                            },
                        )
                        .clicked()
                        {
                            opts.m3e_cfg.mini_player_bg_mode = cur_mode.next();
                            *opts.config_changed = true;
                        }
                    }
                },
            );

            // Bottom inset interactive pill seekbar (`>= 12px` horizontal inset, `>= 8px` lift).
            let seek_left = (card_rect.left() + MINI_SEEK_INSET_X).min(card_rect.right());
            let seek_right = (card_rect.right() - MINI_SEEK_INSET_X).max(seek_left + 1.0);
            let track_bottom = (card_rect.bottom() - MINI_SEEK_BOTTOM_LIFT).max(card_rect.top());
            let seek_hit_rect = Rect::from_min_max(
                pos2(seek_left, (track_bottom - 10.0).max(card_rect.top())),
                pos2(seek_right, (track_bottom + 4.0).min(card_rect.bottom())),
            );
            let (display_ms, seek_commit, seek_preview, _) = step_seek_interaction(
                ui,
                ui.make_persistent_id("bong_mini_seekbar"),
                seek_hit_rect,
                None,
                seek_left,
                seek_right,
                has_track,
                state,
                latch,
                theme,
                now,
                seek_wheel,
                true,
                |hover_t| {
                    let h = 4.0 + 1.5 * hover_t;
                    let rect = Rect::from_min_max(
                        pos2(seek_left, (track_bottom - h).max(card_rect.top())),
                        pos2(seek_right, track_bottom),
                    );
                    (rect, CornerRadius::same((h * 0.5).ceil() as u8))
                },
            );
            player_actions.seek_commit_ms = seek_commit;
            player_actions.seek_preview_ms = seek_preview;

            // Middle-right row: Prev / Play-Pause / Next + downloaded `✓` badge + compact time.
            let mid_rect = Rect::from_min_max(
                pos2(right_left, card_rect.top() + 52.0),
                pos2(right_right, card_rect.top() + 90.0),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(mid_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if mini_icon_button(
                        ui,
                        theme,
                        "bong_mini_prev_btn",
                        vec2(28.0, 28.0),
                        hover_pill,
                        theme.tr("Bài trước", "Previous"),
                        |p, c, hov| {
                            let fg = if hov {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_prev_icon_for_preset(p, theme.classic.id, c, 15.0, fg);
                        },
                    )
                    .clicked()
                    {
                        player_actions.prev = true;
                    }

                    let play_tip = if state.is_playing {
                        theme.tr("Tạm dừng", "Pause")
                    } else {
                        theme.tr("Phát", "Play")
                    };
                    let (play_rect, play_resp) =
                        ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click_and_drag());
                    if play_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let (play_bg, play_fg) = if theme.is_light {
                        (theme.primary, theme.on_primary)
                    } else {
                        (Color32::WHITE, Color32::from_rgb(20, 20, 24))
                    };
                    let grow = if play_resp.hovered() { 1.0 } else { 0.0 };
                    let shape_rect = play_rect.expand(grow * 0.5);
                    let shape_r = if state.is_playing {
                        CornerRadius::same(11)
                    } else {
                        CornerRadius::same((shape_rect.height() * 0.5).round() as u8)
                    };
                    ui.painter().rect_filled(shape_rect, shape_r, play_bg);
                    if state.is_playing {
                        icons::paint_pause_bars(ui.painter(), play_rect.center(), 7.0, play_fg);
                    } else {
                        icons::paint_play_triangle(
                            ui.painter(),
                            play_rect.center(),
                            7.5,
                            play_fg,
                        );
                    }
                    if play_resp.on_hover_text(play_tip).clicked() {
                        player_actions.toggle_pause = true;
                    }

                    if mini_icon_button(
                        ui,
                        theme,
                        "bong_mini_next_btn",
                        vec2(28.0, 28.0),
                        hover_pill,
                        theme.tr("Bài tiếp theo", "Next"),
                        |p, c, hov| {
                            let fg = if hov {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_next_icon_for_preset(p, theme.classic.id, c, 15.0, fg);
                        },
                    )
                    .clicked()
                    {
                        player_actions.next = true;
                    }

                    if let Some(ref track) = state.active_track {
                        let dl_status = frame_download_status(ui.ctx(), track.id);
                        if dl_status != TrackDownloadStatus::NotDownloaded {
                            paint_download_status_badge(ui, dl_status, theme);
                        }
                    }

                    if has_track {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    format_duration_ms(display_ms),
                                    format_duration_ms(state.duration_ms)
                                ))
                                .font(theme.mono(10.5))
                                .color(theme.byline_color()),
                            );
                        });
                    }
                },
            );
        });

    icons::render_unlike_hold_hint(ctx, theme);
    (player_actions, win_actions)
}

#[allow(clippy::too_many_arguments)]
fn mini_icon_button(
    ui: &mut egui::Ui,
    _theme: &BongTheme,
    id_salt: &str,
    size: egui::Vec2,
    hover_pill: Color32,
    tooltip: &str,
    paint_glyph: impl FnOnce(&egui::Painter, Pos2, bool),
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same((size.y * 0.5).round() as u8), hover_pill);
    }
    paint_glyph(ui.painter(), rect.center(), hovered);
    resp.on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, FLUENT_FALLBACK_ACCENT, PresetId, ThemeMode};
    use crate::ui::classic::widgets::set_frame_download_status;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use bong::audio::CrossfadeStyle;
    use bong::config::AppLanguage;
    use bong::models::{RepeatMode, Track};
    use std::collections::HashMap;
    use std::sync::Arc;

    fn sample_state(playing: bool) -> AudioState {
        let track = Track {
            id: 42,
            title: "Tháng Tư Là Lời Nói Dối Của Em".into(),
            artist: "Hà Anh Tuấn".into(),
            duration_ms: 255_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/bong/42".into(),
            transcodings: Vec::new(),
        };
        AudioState {
            is_playing: playing,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 65_000,
            duration_ms: 255_000,
            active_track: Some(track),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2_000,
            crossfade_style: CrossfadeStyle::AutoDj,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        }
    }

    fn collect_texts(out: &egui::FullOutput) -> Vec<String> {
        fn walk(shape: &egui::Shape, acc: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => acc.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, acc);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for cs in &out.shapes {
            walk(&cs.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn mini_player_renders_vi_en_playing_and_idle_across_presets_without_kawarp() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let mut dl_map = HashMap::new();
        dl_map.insert(42, TrackDownloadStatus::Downloaded);
        set_frame_download_status(&ctx, Arc::new(dl_map));

        let mut liked = HashSet::new();
        liked.insert(42);
        let mut latch = SeekLatchState::default();
        let now = Instant::now();

        for (preset, mode, lang, playing) in [
            (PresetId::BetterYtm, ThemeMode::Dark, AppLanguage::Vi, true),
            (PresetId::AppleMusicRefine, ThemeMode::Light, AppLanguage::En, true),
            (PresetId::Spicy, ThemeMode::Dark, AppLanguage::Vi, false),
            (PresetId::Clarity, ThemeMode::Dark, AppLanguage::En, false),
            (PresetId::Fluent, ThemeMode::Light, AppLanguage::Vi, true),
        ] {
            let cfg = AppearanceConfig {
                preset,
                theme_mode: mode,
                language: lang,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
            theme.apply(&ctx);
            let mut state = sample_state(playing);
            if !playing {
                state.active_track = None;
            }
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        vec2(MINI_PLAYER_W, MINI_PLAYER_H),
                    )),
                    time: Some(1.0),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_mini_player(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        &mut latch,
                        None,
                        now,
                    );
                },
            );

            assert!(!out.shapes.is_empty());
            let texts = collect_texts(&out);
            if playing {
                assert!(
                    texts.iter().any(|t| t.contains("Tháng Tư")),
                    "{preset:?} {lang:?}: expected track title in {texts:?}"
                );
                assert!(
                    texts.iter().any(|t| t.contains("01:05 / 04:15")),
                    "{preset:?} {lang:?}: expected elapsed/total timestamp in {texts:?}"
                );
            } else {
                let expected_idle = match lang {
                    AppLanguage::Vi => "Chưa phát bài nào",
                    AppLanguage::En => "Nothing playing",
                };
                assert!(
                    texts.iter().any(|t| t.contains(expected_idle)),
                    "{preset:?} {lang:?}: expected idle title '{expected_idle}' in {texts:?}"
                );
            }
        }
    }

    #[test]
    fn mini_player_renders_all_three_m3e_bg_modes_dark_and_light() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let liked = HashSet::new();
        let mut latch = SeekLatchState::default();
        let now = Instant::now();
        let state = sample_state(true);

        for is_dark in [true, false] {
            let app_pal = crate::ui::m3e::color::generate_palette(
                bong::config::DEFAULT_M3E_SEED,
                bong::config::M3eColorScheme::Expressive,
                bong::config::M3eContrast::Standard,
                is_dark,
            );
            let art_pal = crate::ui::m3e::color::generate_palette(
                [210, 90, 60],
                bong::config::M3eColorScheme::Expressive,
                bong::config::M3eContrast::Standard,
                is_dark,
            );
            let cfg = AppearanceConfig {
                preset: PresetId::Fluent,
                theme_mode: if is_dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                language: AppLanguage::En,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, !is_dark);

            for mode in PlayerSurfaceBgMode::ALL {
                let mut m3e_cfg = M3eConfig {
                    mini_player_bg_mode: mode,
                    ..M3eConfig::default()
                };
                let mut changed = false;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            vec2(MINI_PLAYER_W, MINI_PLAYER_H),
                        )),
                        time: Some(1.0),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = render_mini_player_with_bg(
                            ctx,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            &mut latch,
                            None,
                            now,
                            Some(MiniPlayerBgOpts {
                                m3e_cfg: &mut m3e_cfg,
                                app_palette: &app_pal,
                                album_palette: Some(&art_pal),
                                is_dark,
                                config_changed: &mut changed,
                            }),
                        );
                    },
                );
                let texts = collect_texts(&out);
                assert!(
                    texts.iter().any(|t| t.contains("Tháng Tư")),
                    "{mode:?} dark={is_dark}: missing track title"
                );
                assert!(!changed);
                let has_mesh = out.shapes.iter().any(|cs| {
                    fn walk(s: &egui::Shape) -> bool {
                        match s {
                            egui::Shape::Mesh(m) => m.is_valid() && !m.indices.is_empty(),
                            egui::Shape::Vec(v) => v.iter().any(walk),
                            _ => false,
                        }
                    }
                    walk(&cs.shape)
                });
                match mode {
                    PlayerSurfaceBgMode::Theme => {}
                    PlayerSurfaceBgMode::AppBackdrop | PlayerSurfaceBgMode::AlbumArtTonal => {
                        assert!(has_mesh, "{mode:?} dark={is_dark}: expected vector/tonal mesh");
                    }
                }
            }
        }
    }

    #[test]
    fn mini_player_uses_tonal_24px_card_16px_art_no_border_and_inset_seekbar() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut latch = SeekLatchState::default();
        let state = sample_state(true);
        let liked = HashSet::new();
        let cfg = AppearanceConfig {
            preset: PresetId::Fluent,
            theme_mode: ThemeMode::Dark,
            language: AppLanguage::En,
            ..Default::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
        let card = Rect::from_min_size(Pos2::ZERO, vec2(MINI_PLAYER_W, MINI_PLAYER_H));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(card),
                time: Some(1.0),
                ..Default::default()
            },
            |ctx| {
                let _ = render_mini_player(
                    ctx,
                    &theme,
                    &state,
                    &liked,
                    &mut artwork,
                    &mut latch,
                    None,
                    Instant::now(),
                );
            },
        );
        let mut has_outer_24 = false;
        let mut has_outer_border = false;
        let mut has_concentric_art = false;
        let mut has_inset_lifted_seek = false;
        fn walk(
            s: &egui::Shape,
            card: Rect,
            has_outer_24: &mut bool,
            has_outer_border: &mut bool,
            has_concentric_art: &mut bool,
            has_inset_lifted_seek: &mut bool,
        ) {
            match s {
                egui::Shape::Rect(r) => {
                    if (r.rect.width() - card.width()).abs() < 1.0
                        && (r.rect.height() - card.height()).abs() < 1.0
                    {
                        if r.corner_radius == CornerRadius::same(24) && r.fill.a() == 255 {
                            *has_outer_24 = true;
                        }
                        if r.stroke.width > 0.0 && r.stroke.color != Color32::TRANSPARENT {
                            *has_outer_border = true;
                        }
                    }
                    if (r.rect.left() - 8.0).abs() < 0.5
                        && (r.rect.top() - 8.0).abs() < 0.5
                        && (r.rect.width() - 80.0).abs() < 0.5
                        && r.corner_radius == CornerRadius::same(16)
                    {
                        *has_concentric_art = true;
                    }
                    if r.rect.height() >= 3.5
                        && r.rect.height() <= 6.5
                        && r.rect.left() >= card.left() + 12.0 - 0.1
                        && r.rect.right() <= card.right() - 12.0 + 0.1
                        && card.bottom() - r.rect.bottom() >= 8.0 - 0.1
                    {
                        *has_inset_lifted_seek = true;
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|x| {
                    walk(
                        x,
                        card,
                        has_outer_24,
                        has_outer_border,
                        has_concentric_art,
                        has_inset_lifted_seek,
                    )
                }),
                _ => {}
            }
        }
        for cs in &out.shapes {
            walk(
                &cs.shape,
                card,
                &mut has_outer_24,
                &mut has_outer_border,
                &mut has_concentric_art,
                &mut has_inset_lifted_seek,
            );
        }
        assert!(has_outer_24, "Mini Player outer card must use CornerRadius::same(24)");
        assert!(!has_outer_border, "Mini Player must have zero 1px hard outer border stroke");
        assert!(has_concentric_art, "Mini Player artwork must sit at 8px pad with 16px radius");
        assert!(has_inset_lifted_seek, "Mini Player seekbar must be inset >=12px X and lifted >=8px Y");
    }
}
