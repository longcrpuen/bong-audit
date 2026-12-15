pub mod artist;
pub mod explore;
pub mod home;
pub mod library;
pub mod playlist;
pub mod search;
pub mod settings;

use std::hash::Hash;

use bong::models::{ArtistSummary, PlaylistSummary};
use egui::{
    Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    SmoothShelf, concentric_outer, format_compact_count, paint_artwork_thumb_at, paint_avatar,
};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink};

pub fn render_filter_chips<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    shelf_id: &str,
    items: &[(T, &str)],
    active: T,
    reset_scroll: bool,
) -> Option<T> {
    let mut picked = None;
    SmoothShelf::new(shelf_id, theme)
        .reset(reset_scroll)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for &(value, label) in items {
                    let selected = value == active;
                    let (fill, _, fg) = theme.chip(selected);
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .font(theme.ui_font(13.0))
                            .color(fg),
                    )
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(0.0, theme.classic.chip_height))
                    .corner_radius(CornerRadius::same(theme.classic.chip_radius));
                    if ui.add(btn).clicked() && !selected {
                        picked = Some(value);
                    }
                }
            });
        });
    picked
}

pub fn render_load_more_button(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    has_more: bool,
    is_loading_more: bool,
) -> bool {
    if !has_more && !is_loading_more {
        return false;
    }
    ui.add_space(12.0);
    let mut clicked = false;
    ui.horizontal(|ui| {
        let avail = ui.available_width();
        let btn_w = 148.0_f32.min(avail.max(80.0));
        let pad = ((avail - btn_w) * 0.5).max(0.0);
        if pad > 0.0 {
            ui.add_space(pad);
        }
        let (fill, _hover, fg) = theme.secondary_button();
        let label = if is_loading_more {
            "Đang tải thêm..."
        } else {
            "Tải thêm"
        };
        let btn = egui::Button::new(RichText::new(label).font(theme.medium(13.0)).color(fg))
            .fill(fill)
            .stroke(Stroke::NONE)
            .min_size(vec2(btn_w, 34.0))
            .corner_radius(CornerRadius::same(theme.classic.chip_radius));
        let resp = ui.add_enabled(!is_loading_more, btn);
        if resp.clicked() && !is_loading_more {
            clicked = true;
        }
    });
    clicked
}

pub fn render_playlist_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    pl: &PlaylistSummary,
) -> bool {
    let card_w = 142.0_f32;
    let card_h = 212.0_f32;
    let expected = Rect::from_min_size(ui.cursor().min, vec2(card_w, card_h));
    if !ui.is_rect_visible(expected) {
        ui.allocate_space(vec2(card_w, card_h));
        return false;
    }

    let base_id = ui.make_persistent_id(id_salt);
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        vec2(card_w, card_h),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_size(vec2(card_w, card_h));
            ui.set_max_size(vec2(card_w, card_h));
            let (card_rect, card_resp) =
                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
            let pointer_in = card_resp.hovered() || ui.rect_contains_pointer(card_rect);
            if pointer_in {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let h = anim_bool_timed(
                ui.ctx(),
                base_id.with("hov"),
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
                        let sub = if pl.creator.is_empty() {
                            format!("{} bài", pl.track_count)
                        } else {
                            pl.creator.clone()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(sub)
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
                clicked = true;
            }
        },
    );
    clicked
}

pub fn render_playlist_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    pl: &PlaylistSummary,
) -> bool {
    let row_w = ui.available_width().max(180.0);
    let row_h = theme.classic.row_look.height;
    let base_id = ui.make_persistent_id(id_salt);
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return false;
    }
    let pointer_in = ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let h = anim_bool_timed(
        ui.ctx(),
        base_id.with("hov"),
        pointer_in,
        theme.scaled_anim_secs(0.10),
    );
    let look = theme.classic.row_look;
    if h > 0.004 {
        ui.painter().rect_filled(
            row_rect,
            CornerRadius::same(look.radius),
            unorm_ink(theme.is_light, (look.hover_alpha * h).clamp(0.0, 0.25)),
        );
    }

    let art_dim = 46.0_f32;
    let pad_x = 12.0_f32;
    let art_rect = Rect::from_min_size(
        pos2(row_rect.left() + pad_x, row_rect.center().y - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    paint_artwork_thumb_at(
        ui,
        artwork,
        pl.artwork_url.as_deref(),
        pl.title.chars().next(),
        art_rect,
        CornerRadius::same(theme.classic.thumb_radius),
        theme,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    );

    let text_left = art_rect.right() + 14.0;
    let right_pad = 12.0_f32;
    let count_label = format!("{} bài hát", pl.track_count);
    let count_w = 78.0_f32;
    let text_right = (row_rect.right() - right_pad - count_w).max(text_left + 80.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 8.0),
        pos2(text_right, row_rect.bottom() - 8.0),
    );

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add(
                egui::Label::new(
                    RichText::new(&pl.title)
                        .font(theme.semibold(14.0))
                        .color(theme.on_surface),
                )
                .truncate()
                .selectable(false),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let kind = if pl.is_album { "Album" } else { "Playlist" };
                ui.add(
                    egui::Label::new(
                        RichText::new(kind)
                            .font(theme.ui_font(11.0))
                            .color(theme.primary),
                    )
                    .selectable(false),
                );
                if !pl.creator.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("• {}", pl.creator))
                                .font(theme.body_font(12.5))
                                .color(theme.on_surface_variant),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }
            });
        },
    );

    let right_rect = Rect::from_min_max(
        pos2(text_right + 8.0, row_rect.top()),
        pos2(row_rect.right() - right_pad, row_rect.bottom()),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(count_label)
                        .font(theme.regular(12.0))
                        .color(theme.text_faint),
                )
                .selectable(false),
            );
        },
    );

    row_resp.clicked()
}

pub fn render_artist_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    artist: &ArtistSummary,
) -> bool {
    let row_w = ui.available_width().max(180.0);
    let row_h = theme.classic.row_look.height;
    let base_id = ui.make_persistent_id(id_salt);
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return false;
    }
    let pointer_in = ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let h = anim_bool_timed(
        ui.ctx(),
        base_id.with("hov"),
        pointer_in,
        theme.scaled_anim_secs(0.10),
    );
    let look = theme.classic.row_look;
    if h > 0.004 {
        ui.painter().rect_filled(
            row_rect,
            CornerRadius::same(look.radius),
            unorm_ink(theme.is_light, (look.hover_alpha * h).clamp(0.0, 0.25)),
        );
    }

    let art_dim = 46.0_f32;
    let pad_x = 12.0_f32;
    let avatar_slot = Rect::from_min_size(
        pos2(row_rect.left() + pad_x, row_rect.center().y - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(avatar_slot)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            paint_avatar(ui, artwork, artist.avatar_url.as_deref(), art_dim, theme);
        },
    );

    let text_left = avatar_slot.right() + 14.0;
    let right_pad = 12.0_f32;
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 8.0),
        pos2((row_rect.right() - right_pad).max(text_left + 80.0), row_rect.bottom() - 8.0),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add(
                egui::Label::new(
                    RichText::new(&artist.username)
                        .font(theme.semibold(14.0))
                        .color(theme.on_surface),
                )
                .truncate()
                .selectable(false),
            );
            let meta = format!(
                "{} người theo dõi • {} bài hát",
                format_compact_count(artist.followers_count),
                artist.track_count
            );
            ui.add(
                egui::Label::new(
                    RichText::new(meta)
                        .font(theme.regular(12.0))
                        .color(theme.on_surface_variant),
                )
                .truncate()
                .selectable(false),
            );
        },
    );

    row_resp.clicked()
}

#[cfg(test)]
pub(crate) mod test_support {
    use bong::audio::AudioState;
    use bong::models::{CrossfadeStyle, RepeatMode, Track};
    use egui::{Color32, Pos2, Rect, vec2};

    use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
    use crate::ui::classic::theme::BongTheme;
    use crate::ui::fonts::configure_vietnamese_fonts;

    pub fn sample_track(id: u64, title: &str, artist: &str) -> Track {
        Track {
            id,
            title: title.into(),
            artist: artist.into(),
            duration_ms: 195_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/artist/{id}"),
            transcodings: Vec::new(),
        }
    }

    pub fn sample_audio_state(active: Option<Track>) -> AudioState {
        AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 12_000,
            duration_ms: 195_000,
            active_track: active,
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
        }
    }

    pub fn run_all_presets_modes_widths(mut render: impl FnMut(&egui::Context, &BongTheme)) {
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
                for width in [1280.0_f32, 640.0] {
                    let ctx = egui::Context::default();
                    configure_vietnamese_fonts(&ctx);
                    theme.apply(&ctx);
                    let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0));
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            time: Some(1.0),
                            ..Default::default()
                        },
                        |ctx| render(ctx, &theme),
                    );
                    assert!(
                        !out.shapes.is_empty(),
                        "empty frame on {preset:?} {mode:?} {width}px"
                    );
                }
            }
        }
    }
}
