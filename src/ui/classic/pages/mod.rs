pub mod artist;
pub mod explore;
pub mod feed;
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
    SQUARE_CARD_ARTIST_FONT_PX, SQUARE_CARD_TITLE_FONT_PX, SmoothShelf, clickable_artist_label,
    clickable_artist_label_colored, collapse_line_breaks, concentric_outer, format_compact_count,
    is_pointer_dragging, paint_artwork_thumb_at, paint_avatar, square_card_metrics,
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
            theme.tr("Đang tải thêm...", "Loading more...")
        } else {
            theme.tr("Tải thêm", "Load more")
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaylistCardOutcome {
    pub clicked: bool,
    pub artist_clicked: bool,
}

pub fn render_playlist_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    pl: &PlaylistSummary,
) -> PlaylistCardOutcome {
    let m = square_card_metrics(ui.ctx(), theme);
    let card_w = m.card_w;
    let card_h = m.card_h;
    let expected = Rect::from_min_size(ui.cursor().min, vec2(card_w, card_h));
    if !ui.is_rect_visible(expected) {
        ui.allocate_space(vec2(card_w, card_h));
        return PlaylistCardOutcome::default();
    }

    let base_id = ui.make_persistent_id(id_salt);
    let mut out = PlaylistCardOutcome::default();
    ui.allocate_ui_with_layout(
        vec2(card_w, card_h),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_size(vec2(card_w, card_h));
            ui.set_max_size(vec2(card_w, card_h));
            let (card_rect, card_resp) =
                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
            let dragging_any = is_pointer_dragging(ui);
            let pointer_in =
                !dragging_any && (card_resp.hovered() || ui.rect_contains_pointer(card_rect));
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
            let art_corner = CornerRadius::same(theme.classic.cover_radius.min(24));
            let card_corner = CornerRadius::same(concentric_outer(art_corner.nw, m.pad_x));
            if theme.classic.card_fill > 0.0 {
                let a = (theme.classic.card_fill + card_look.hover_bg_alpha * 0.5 * h)
                    .clamp(0.0, 0.25);
                ui.painter()
                    .rect_filled(card_rect, card_corner, unorm_ink(theme.is_light, a));
            } else if h > 0.004 && card_look.hover_bg_alpha > 0.001 {
                ui.painter().rect_filled(
                    card_rect,
                    card_corner,
                    unorm_ink(theme.is_light, card_look.hover_bg_alpha * h),
                );
            }
            if theme.classic.card_stroke > 0.0 {
                ui.painter().rect_stroke(
                    card_rect,
                    card_corner,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, theme.classic.card_stroke)),
                    StrokeKind::Inside,
                );
            }

            let art_slot = Rect::from_min_size(
                card_rect.min + vec2(m.pad_x, m.pad_top),
                vec2(m.img_size, m.img_size),
            );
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
            if h > 0.004 {
                ui.painter().rect_filled(
                    art_rect,
                    art_corner,
                    unorm_black(card_look.image_dim * h),
                );
            }
            if card_look.image_outline > 0.001 {
                ui.painter().rect_stroke(
                    art_rect,
                    art_corner,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, card_look.image_outline)),
                    StrokeKind::Inside,
                );
            }

            let text_left = art_slot.left();
            let text_w = m.img_size;
            let clean_title = collapse_line_breaks(&pl.title).into_owned();
            let title_font = theme.semibold(SQUARE_CARD_TITLE_FONT_PX);
            let make_title_job = |break_anywhere: bool| {
                let mut job = egui::text::LayoutJob::simple(
                    clean_title.clone(),
                    title_font.clone(),
                    theme.on_surface,
                    text_w,
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: text_w,
                    max_rows: 2,
                    break_anywhere,
                    overflow_character: Some('…'),
                };
                job
            };
            let mut title_galley = ui.painter().layout_job(make_title_job(false));
            if title_galley.size().x > text_w + 0.5 {
                title_galley = ui.painter().layout_job(make_title_job(true));
            }
            let title_h = title_galley.size().y.min(2.0 * m.title_line_h);
            let title_pos = pos2(text_left, art_slot.bottom() + m.title_gap);
            ui.painter().galley(title_pos, title_galley, theme.on_surface);

            let sub_y = title_pos.y + title_h + m.artist_gap;
            let sub_rect =
                Rect::from_min_size(pos2(text_left, sub_y), vec2(text_w, m.artist_line_h));
            let mut secondary_interacted = false;
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(base_id.with("sub_slot"))
                    .max_rect(sub_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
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
                    if !pl.creator.trim().is_empty() {
                        let artist_resp = clickable_artist_label_colored(
                            ui,
                            theme,
                            &pl.creator,
                            SQUARE_CARD_ARTIST_FONT_PX,
                            theme.card_subtitle_color(),
                        );
                        if artist_resp.clicked() {
                            out.artist_clicked = true;
                            secondary_interacted = true;
                        } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
                            secondary_interacted = true;
                        }
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{} {}",
                                    pl.track_count,
                                    theme.tr("bài", "tracks")
                                ))
                                .font(theme.body_font(SQUARE_CARD_ARTIST_FONT_PX))
                                .color(theme.card_subtitle_color()),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    }
                },
            );

            if !secondary_interacted && card_resp.clicked() {
                out.clicked = true;
            }
        },
    );
    out
}

pub fn render_playlist_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    pl: &PlaylistSummary,
) -> PlaylistCardOutcome {
    let row_w = ui.available_width().max(180.0);
    let row_h = theme.classic.row_look.height;
    let base_id = ui.make_persistent_id(id_salt);
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return PlaylistCardOutcome::default();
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
    let count_label = format!("{} {}", pl.track_count, theme.tr("bài hát", "tracks"));
    let count_w = 78.0_f32;
    let text_right = (row_rect.right() - right_pad - count_w).max(text_left + 80.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 8.0),
        pos2(text_right, row_rect.bottom() - 8.0),
    );

    let mut out = PlaylistCardOutcome::default();
    let mut secondary_interacted = false;
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(base_id.with("text_slot"))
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
                if !pl.creator.trim().is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new("•")
                                .font(theme.body_font(12.5))
                                .color(theme.on_surface_variant),
                        )
                        .selectable(false),
                    );
                    let artist_resp = clickable_artist_label(ui, theme, &pl.creator, 12.5);
                    if artist_resp.clicked() {
                        out.artist_clicked = true;
                        secondary_interacted = true;
                    } else if artist_resp.hovered() || artist_resp.is_pointer_button_down_on() {
                        secondary_interacted = true;
                    }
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

    out.clicked = !secondary_interacted && row_resp.clicked();
    out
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
                "{} {} • {} {}",
                format_compact_count(artist.followers_count),
                theme.tr("người theo dõi", "followers"),
                artist.track_count,
                theme.tr("bài hát", "tracks")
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
            active_stream_preset: None,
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
