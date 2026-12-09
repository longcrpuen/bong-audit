use std::collections::HashSet;
use std::hash::Hash;

use bong::models::{ArtistSummary, CrossfadeStyle, PlayHistoryEntry, PlaylistSummary, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText, Sense,
    Stroke, UiBuilder, pos2, vec2,
};

use crate::ui::arrive;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::format_duration_ms;
use crate::ui::icons::{self, HeartAction};
use crate::ui::theme::{BongTheme, anim_bool_timed, medium, regular};
use crate::ui::LibrarySubTab;

const ROW_MENU_MEMORY_KEY: &str = "bong_track_row_menu";
pub(crate) const TRACK_ROW_HEIGHT: f32 = 56.0;
pub(crate) const TRACK_ROW_GAP: f32 = 4.0;
pub(crate) const TRACK_THUMB_PX: f32 = 40.0;
pub(crate) const TRACK_THUMB_RADIUS: u8 = 6;
pub const ROW_PILL_RADIUS: u8 = 14;

#[derive(Debug, Default)]
pub struct ViewsActions {
    pub set_queue_and_play: Option<(Vec<Track>, usize)>,
    pub play_next: Option<Track>,
    pub enqueue: Option<Track>,
    pub copy_url: Option<String>,
    pub toggle_like: Option<Track>,
    pub play_queue_index: Option<usize>,
    pub remove_queue_index: Option<usize>,
    pub clear_queue: bool,
    pub play_history_entry: Option<PlayHistoryEntry>,
    pub refresh_history: bool,
    pub switch_library_subtab: Option<LibrarySubTab>,
    pub select_explore_vibe: Option<&'static str>,
    pub clear_error: bool,
    pub set_crossfade_ms: Option<u32>,
    pub set_crossfade_style: Option<CrossfadeStyle>,
    pub set_volume: Option<f32>,
    pub set_auto_radio_enabled: Option<bool>,
    pub go_search: bool,
    pub open_artist_detail: Option<ArtistSummary>,
    pub open_artist_by_name: Option<(String, String)>,
    pub open_playlist_detail: Option<PlaylistSummary>,
    pub close_search_detail: bool,
    pub close_artist_page: bool,
    pub toggle_pause: bool,
    pub prev: bool,
    pub next: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TrackRowOutcome {
    pub row_clicked: bool,
    pub artist_clicked: bool,
    pub play_next_clicked: bool,
    pub enqueue_clicked: bool,
    pub copy_url_clicked: bool,
    pub like_clicked: bool,
}

/// Renders a single-line truncated clickable artist name with pointing-hand cursor and
/// subtle hover highlight + underline (`ytm-rs` parity).
pub fn clickable_artist_label(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artist: &str,
    font_size: f32,
) -> egui::Response {
    let max_w = ui.available_width().max(24.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        artist.to_owned(),
        regular(font_size),
        theme.on_surface_variant,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let size = vec2(galley.size().x.min(max_w), galley.size().y.max(font_size + 2.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let color = if hovered {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    ui.painter()
        .galley(pos2(rect.left(), rect.center().y - galley.size().y * 0.5), galley, color);
    if hovered {
        let y = (rect.bottom() - 1.0).min(rect.center().y + font_size * 0.55);
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
        );
    }
    resp
}

pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn empty_box(ui: &mut egui::Ui, theme: &BongTheme, msg: &str) {
    Frame::new()
        .fill(theme.panel_fill(theme.surface_container_low))
        .corner_radius(CornerRadius::same(16))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(msg).color(theme.on_surface_variant));
            });
        });
}

pub fn render_error_banner(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    error_msg: Option<&str>,
    has_dismissable_error: bool,
    actions: &mut ViewsActions,
) {
    if let Some(err) = error_msg {
        ui.add_space(6.0);
        Frame::new()
            .fill(theme.error_container)
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Lỗi: {err}")).color(theme.error));
                        if has_dismissable_error && ui.small_button("Đóng").clicked() {
                            actions.clear_error = true;
                        }
                    });
                });
            });
    }
}

/// Paints a translucent dark scrim and centered white Play circle overlay over an artwork rect.
pub fn paint_artwork_play_overlay(
    painter: &egui::Painter,
    art_rect: Rect,
    rounding: CornerRadius,
    icon_size: f32,
) {
    painter.rect_filled(
        art_rect,
        rounding,
        Color32::from_rgba_unmultiplied(0, 0, 0, 108),
    );
    let badge_r = (art_rect.width().min(art_rect.height()) * 0.28).clamp(11.0, 20.0);
    painter.circle_filled(
        art_rect.center(),
        badge_r,
        Color32::from_rgba_unmultiplied(16, 14, 14, 195),
    );
    icons::paint_play_icon(painter, art_rect.center(), icon_size, Color32::WHITE);
}

fn active_row_menu_id(ctx: &egui::Context) -> Option<Id> {
    ctx.memory(|m| m.data.get_temp::<Option<Id>>(Id::new(ROW_MENU_MEMORY_KEY)).flatten())
}

pub(crate) fn close_active_row_menu(ctx: &egui::Context) {
    set_active_row_menu_id(ctx, None);
}

fn set_active_row_menu_id(ctx: &egui::Context, id: Option<Id>) {
    ctx.memory_mut(|m| m.data.insert_temp(Id::new(ROW_MENU_MEMORY_KEY), id));
}

/// Renders the 3-dot context menu trigger and its foreground popup for a track row or hero card.
/// Returns `(play_next_clicked, enqueue_clicked, copy_url_clicked, menu_open, button_interacted)`.
#[allow(clippy::too_many_arguments)]
pub fn render_track_context_menu_button(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    menu_id: Id,
    visible: bool,
    button_size: egui::Vec2,
    icon_size: f32,
) -> (bool, bool, bool, bool, bool) {
    let mut play_next_clicked = false;
    let mut enqueue_clicked = false;
    let mut copy_url_clicked = false;

    let menu_open = active_row_menu_id(ui.ctx()) == Some(menu_id);
    let show_btn = visible || menu_open;

    let (more_rect, more_resp) = ui.allocate_exact_size(
        button_size,
        if show_btn {
            Sense::click()
        } else {
            Sense::empty()
        },
    );

    let mut btn_interacted = false;
    if show_btn {
        let hovered = more_resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if hovered || menu_open {
            ui.painter().rect_filled(
                more_rect,
                CornerRadius::same((button_size.y * 0.5).round() as u8),
                theme.surface_container_high,
            );
        }
        let fg = if hovered || menu_open {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        icons::paint_more_vert_icon(ui.painter(), more_rect.center(), icon_size, fg);

        if more_resp.clicked() {
            set_active_row_menu_id(ui.ctx(), if menu_open { None } else { Some(menu_id) });
        }
        if more_resp.clicked() || more_resp.is_pointer_button_down_on() || hovered {
            btn_interacted = true;
        }
    }

    let is_open_now = active_row_menu_id(ui.ctx()) == Some(menu_id);
    if is_open_now {
        btn_interacted = true;
        let menu_w = 192.0_f32;
        let approx_h = 114.0_f32;
        let screen = ui.ctx().screen_rect();
        let x = (more_rect.right() - menu_w)
            .clamp(screen.left() + 8.0, (screen.right() - menu_w - 8.0).max(screen.left() + 8.0));
        let y = if more_rect.bottom() + 4.0 + approx_h > screen.bottom() - 8.0 {
            (more_rect.top() - 4.0 - approx_h).max(screen.top() + 8.0)
        } else {
            more_rect.bottom() + 4.0
        };

        let mut close_menu = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let area_resp = egui::Area::new(menu_id.with("popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme.surface_container_highest)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 12.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (idx, label) in [
                            "Phát tiếp theo",
                            "Thêm vào hàng đợi",
                            "Sao chép liên kết",
                        ]
                        .iter()
                        .enumerate()
                        {
                            let item_w = ui.available_width();
                            let (item_rect, item_resp) =
                                ui.allocate_exact_size(vec2(item_w, 32.0), Sense::click());
                            let item_hov = item_resp.hovered();
                            if item_hov {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                ui.painter().rect_filled(
                                    item_rect,
                                    CornerRadius::same(8),
                                    theme.secondary_container,
                                );
                            }
                            let fg = if item_hov {
                                theme.on_secondary_container
                            } else {
                                theme.on_surface
                            };
                            ui.painter().text(
                                pos2(item_rect.left() + 10.0, item_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                *label,
                                egui::FontId::proportional(13.0),
                                fg,
                            );
                            if item_resp.clicked() {
                                match idx {
                                    0 => play_next_clicked = true,
                                    1 => enqueue_clicked = true,
                                    _ => copy_url_clicked = true,
                                }
                                close_menu = true;
                            }
                        }
                    });
            });

        let popup_rect = area_resp.response.rect;
        if !close_menu {
            let outside_press = ui.input(|i| {
                let pressed = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
                pressed
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !popup_rect.contains(p) && !more_rect.contains(p)
                    })
            });
            if outside_press {
                close_menu = true;
            }
        }
        if close_menu {
            set_active_row_menu_id(ui.ctx(), None);
        }
    }

    (
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        is_open_now,
        btn_interacted,
    )
}

pub(crate) fn row_pill_rect(row_rect: Rect) -> Rect {
    row_rect
}

/// Computes `ytm-rs` 1:1 row background pill color:
/// - Rest (`!is_current && hover_t <= 0.0`): `None` (100% `Color32::TRANSPARENT`).
/// - Non-active hover: `Color32::from_white_alpha((0.07 * hover_t * 255.0) as u8)`.
/// - Active playing row: `Color32::from_white_alpha(((0.07 + 0.05 * hover_t) * 255.0) as u8)`.
pub fn row_pill_fill(is_current: bool, hover_t: f32) -> Option<Color32> {
    let hover_t = hover_t.clamp(0.0, 1.0);
    if is_current {
        let a = ((0.07 + 0.05 * hover_t) * 255.0) as u8;
        Some(Color32::from_white_alpha(a))
    } else if hover_t > 0.0 {
        let a = (0.07 * hover_t * 255.0) as u8;
        (a > 0).then_some(Color32::from_white_alpha(a))
    } else {
        None
    }
}

pub fn row_pill_fill_for_theme(
    theme: &BongTheme,
    is_current: bool,
    hover_t: f32,
) -> Option<Color32> {
    if !theme.is_light {
        return row_pill_fill(is_current, hover_t);
    }
    let hover_t = hover_t.clamp(0.0, 1.0);
    if is_current {
        let a = ((0.07 + 0.05 * hover_t) * 255.0) as u8;
        Some(Color32::from_black_alpha(a))
    } else if hover_t > 0.0 {
        let a = (0.07 * hover_t * 255.0) as u8;
        (a > 0).then_some(Color32::from_black_alpha(a))
    } else {
        None
    }
}

/// Paints `ytm-rs` 1:1 row thumbnail overlay:
/// - Active row: `rgba(0, 0, 0, 0.45)` dim + 3-bar white equalizer on `art_rect.shrink(10.0)`.
/// - Hovered inactive row: `rgba(0, 0, 0, 0.50)` dim + centered white play triangle (`r = 7.0`).
pub(crate) fn paint_row_thumb_overlay(
    ui: &egui::Ui,
    eq_id: Id,
    art_rect: Rect,
    rounding: CornerRadius,
    is_active: bool,
    is_playing: bool,
    hovered: bool,
) {
    let opacity = ui.opacity();
    if is_active {
        ui.painter().rect_filled(
            art_rect,
            rounding,
            Color32::from_black_alpha(115).gamma_multiply(opacity),
        );
        let eq_rect = art_rect.shrink(10.0);
        icons::paint_equalizer_bars(ui, eq_id, eq_rect, is_playing);
    } else if hovered {
        ui.painter().rect_filled(
            art_rect,
            rounding,
            Color32::from_black_alpha(128).gamma_multiply(opacity),
        );
        let c = art_rect.center();
        let r = 7.0_f32;
        let pts = vec![
            c + vec2(-r * 0.72, -r),
            c + vec2(r * 0.96, 0.0),
            c + vec2(-r * 0.72, r),
        ];
        ui.painter().add(egui::epaint::PathShape::convex_polygon(
            pts,
            Color32::WHITE.gamma_multiply(opacity),
            Stroke::NONE,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_track_row_core(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
    row_width: f32,
    row_height: f32,
    art_dim: f32,
    show_duration: bool,
) -> TrackRowOutcome {
    let base_id = ui.make_persistent_id(id_salt);
    let heart_salt = base_id.with("heart");
    let menu_id = base_id.with("menu");

    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_width, row_height), Sense::click());
    let menu_open = active_row_menu_id(ui.ctx()) == Some(menu_id);
    let pointer_in = row_resp.hovered() || ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = anim_bool_timed(
        ui.ctx(),
        base_id.with("hov"),
        pointer_in || menu_open,
        theme.scaled_anim_secs(0.15),
    );
    if let Some(fill) = row_pill_fill_for_theme(theme, is_active, hover_t) {
        ui.painter().rect_filled(
            row_pill_rect(row_rect),
            CornerRadius::same(theme.classic.row_radius),
            fill.gamma_multiply(ui.opacity()),
        );
    }

    let mut artist_clicked = false;
    let mut play_next_clicked = false;
    let mut enqueue_clicked = false;
    let mut copy_url_clicked = false;
    let mut like_clicked = false;
    let mut secondary_interacted = false;

    let cy = row_rect.center().y;
    let pad_x = 10.0_f32;
    let thumb_rounding = CornerRadius::same(theme.classic.thumb_radius);
    let art_slot = Rect::from_min_size(
        pos2(row_rect.left() + pad_x, cy - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    let mut art_rect = art_slot;
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(art_slot)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            art_rect = paint_artwork_thumb(
                ui,
                artwork,
                artwork_url,
                title.chars().next(),
                vec2(art_dim, art_dim),
                thumb_rounding,
                theme,
            );
        },
    );
    paint_row_thumb_overlay(
        ui,
        base_id.with("eq"),
        art_rect,
        thumb_rounding,
        is_active,
        is_playing,
        pointer_in,
    );

    let right_controls_w = if show_duration { 118.0 } else { 66.0 };
    let right_rect = Rect::from_min_max(
        pos2(
            (row_rect.right() - pad_x - right_controls_w).max(art_rect.right() + 14.0),
            row_rect.top(),
        ),
        pos2(row_rect.right() - pad_x, row_rect.bottom()),
    );

    let text_x = art_rect.right() + 14.0;
    let text_w = (right_rect.left() - text_x - 8.0).max(48.0);
    let title_color = if is_active {
        let cover_acc = artwork_url.and_then(|u| artwork.accent_color(u));
        theme.active_row_title_color(cover_acc)
    } else {
        theme.on_surface
    };

    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title.to_owned(),
        medium(14.5),
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter()
        .galley(pos2(text_x, cy - 18.0), title_galley, title_color);

    let mut artist_job = egui::text::LayoutJob::simple_singleline(
        artist.to_owned(),
        regular(13.0),
        theme.on_surface_variant,
    );
    artist_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let artist_galley = ui.painter().layout_job(artist_job);
    let artist_sz = vec2(
        artist_galley.size().x.min(text_w).max(1.0),
        artist_galley.size().y.max(15.0),
    );
    let artist_rect = Rect::from_min_size(pos2(text_x, cy + 2.0), artist_sz);
    let artist_resp = ui.interact(artist_rect, base_id.with("artist"), Sense::click());
    let artist_hovered = artist_resp.hovered();
    if artist_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let artist_fg = if artist_hovered {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    ui.painter()
        .galley(pos2(text_x, cy + 2.0), artist_galley, artist_fg);
    if artist_hovered {
        let ul_y = (artist_rect.bottom() - 1.0).min(cy + 16.0);
        ui.painter().line_segment(
            [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
        );
    }
    if artist_resp.clicked() {
        artist_clicked = true;
        secondary_interacted = true;
    } else if artist_hovered || artist_resp.is_pointer_button_down_on() {
        secondary_interacted = true;
    }

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (pn, enq, copy, _, menu_interacted) = render_track_context_menu_button(
                ui,
                theme,
                menu_id,
                pointer_in,
                vec2(28.0, 28.0),
                15.0,
            );
            play_next_clicked = pn;
            enqueue_clicked = enq;
            copy_url_clicked = copy;
            if menu_interacted {
                secondary_interacted = true;
            }

            let show_heart = pointer_in || is_liked || menu_open;
            if show_heart {
                let (heart_act, heart_resp) = icons::borderless_heart_button(
                    ui,
                    heart_salt,
                    is_liked,
                    vec2(28.0, 28.0),
                    18.0,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    like_clicked = true;
                }
                if heart_resp.clicked()
                    || heart_resp.is_pointer_button_down_on()
                    || heart_resp.hovered()
                {
                    secondary_interacted = true;
                }
            } else {
                ui.allocate_exact_size(vec2(28.0, 28.0), Sense::empty());
            }

            if show_duration {
                ui.add(
                    egui::Label::new(
                        RichText::new(format_duration_ms(duration_ms))
                            .monospace()
                            .size(12.0)
                            .color(theme.text_faint),
                    )
                    .selectable(false),
                );
            }
        },
    );

    TrackRowOutcome {
        row_clicked: !secondary_interacted && row_resp.clicked(),
        artist_clicked,
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        like_clicked,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_clickable_track_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    title: &str,
    artist: &str,
    duration_ms: u64,
    artwork_url: Option<&str>,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
) -> TrackRowOutcome {
    let row_w = ui.available_width();
    render_track_row_core(
        ui,
        theme,
        artwork,
        id_salt,
        title,
        artist,
        duration_ms,
        artwork_url,
        is_active,
        is_playing,
        is_liked,
        row_w,
        TRACK_ROW_HEIGHT,
        TRACK_THUMB_PX,
        true,
    )
}

/// Compact borderless `56px` track tile (`40x40` artwork, hover play / animated EQ, borderless Heart,
/// 3-dot menu, clickable artist) for multi-column grids like `Gợi ý theo vibe`.
#[allow(clippy::too_many_arguments)]
pub fn render_compact_track_tile(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl Hash,
    track: &Track,
    width: f32,
    is_active: bool,
    is_playing: bool,
    is_liked: bool,
) -> TrackRowOutcome {
    render_track_row_core(
        ui,
        theme,
        artwork,
        id_salt,
        &track.title,
        &track.artist,
        track.duration_ms,
        track.artwork_url.as_deref(),
        is_active,
        is_playing,
        is_liked,
        width,
        TRACK_ROW_HEIGHT,
        TRACK_THUMB_PX,
        false,
    )
}

pub fn apply_track_row_outcome(
    outcome: TrackRowOutcome,
    track: &Track,
    queue_tracks: &[Track],
    idx: usize,
    actions: &mut ViewsActions,
) {
    if outcome.artist_clicked {
        actions.open_artist_by_name = Some((track.artist.clone(), track.permalink_url.clone()));
    }
    if outcome.play_next_clicked {
        actions.play_next = Some(track.clone());
    }
    if outcome.enqueue_clicked {
        actions.enqueue = Some(track.clone());
    }
    if outcome.copy_url_clicked {
        actions.copy_url = Some(track.permalink_url.clone());
    }
    if outcome.like_clicked {
        actions.toggle_like = Some(track.clone());
    }
    if outcome.row_clicked {
        actions.set_queue_and_play = Some((queue_tracks.to_vec(), idx));
    }
}

/// Computes the visible index range `(first, last_exclusive)` for fixed-height virtualized rows
/// inside `clip_rect`, including a small overscan margin to keep scrolling seamless.
pub fn visible_rows_range(
    total: usize,
    origin_y: f32,
    stride: f32,
    clip_rect: Rect,
) -> (usize, usize) {
    if total == 0 || stride <= 0.0 {
        return (0, 0);
    }
    let overscan = 2usize;
    let rel_top = (clip_rect.top() - origin_y).max(0.0);
    let rel_bot = (clip_rect.bottom() - origin_y).max(0.0);
    let first = ((rel_top / stride).floor() as usize)
        .saturating_sub(overscan)
        .min(total);
    let last = (((rel_bot / stride).ceil() as usize) + overscan).min(total);
    (first, last.max(first))
}

/// Renders virtualized track rows inline inside an existing scroll container, skipping
/// offscreen rows outside `ui.clip_rect()`.
#[allow(clippy::too_many_arguments)]
pub fn render_track_rows_slice(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    rows: &[Track],
    queue_tracks: &[Track],
    index_offset: usize,
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    group_key: &str,
    actions: &mut ViewsActions,
) {
    if rows.is_empty() {
        return;
    }
    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
    let stride = TRACK_ROW_HEIGHT + TRACK_ROW_GAP;
    let list_since = arrive::group(ui, ("track_list", group_key));
    let (first, last) = visible_rows_range(rows.len(), ui.cursor().min.y, stride, ui.clip_rect());

    if first > 0 {
        let top_h = (first as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), top_h));
    }

    for (local_idx, track) in rows.iter().enumerate().take(last).skip(first) {
        let queue_idx = index_offset + local_idx;
        arrive::item(ui, list_since, local_idx, arrive::RISE, |ui| {
            let is_active = active_id == Some(track.id);
            let is_liked = liked_ids.contains(&track.id);
            let outcome = render_clickable_track_row(
                ui,
                theme,
                artwork,
                ("track_list_row", group_key, queue_idx, track.id),
                &track.title,
                &track.artist,
                track.duration_ms,
                track.artwork_url.as_deref(),
                is_active,
                is_playing,
                is_liked,
            );
            apply_track_row_outcome(outcome, track, queue_tracks, queue_idx, actions);
        });
    }

    if last < rows.len() {
        let rem = rows.len() - last;
        let bot_h = (rem as f32 * stride - TRACK_ROW_GAP).max(0.0);
        ui.allocate_space(vec2(ui.available_width().max(1.0), bot_h));
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_track_list(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    tracks: &[Track],
    active_id: Option<u64>,
    is_playing: bool,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    scroll_id: &str,
    actions: &mut ViewsActions,
) {
    if tracks.is_empty() {
        empty_box(ui, theme, "Chưa có bài hát nào để hiển thị.");
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            render_track_rows_slice(
                ui,
                theme,
                tracks,
                tracks,
                0,
                active_id,
                is_playing,
                liked_ids,
                artwork,
                scroll_id,
                actions,
            );
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn hover_pill_never_milky() {
        assert!(row_pill_fill(false, 1.0).unwrap().a() <= 18);
        assert!(row_pill_fill(true, 1.0).unwrap().a() <= 30);
    }

    use super::*;
    use crate::ui::theme::ThemePreset;

    fn sample_track(id: u64) -> Track {
        Track {
            id,
            title: format!("Track {id}"),
            artist: "Artist".into(),
            duration_ms: 185_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/track-{id}"),
            transcodings: Vec::new(),
        }
    }

    #[test]
    fn format_compact_count_formats_units() {
        assert_eq!(format_compact_count(42), "42");
        assert_eq!(format_compact_count(1_500), "1.5K");
        assert_eq!(format_compact_count(2_350_000), "2.4M");
    }

    #[test]
    fn apply_track_row_outcome_populates_all_actions() {
        let t1 = sample_track(1);
        let t2 = sample_track(2);
        let list = vec![t1.clone(), t2.clone()];
        let mut actions = ViewsActions::default();

        apply_track_row_outcome(
            TrackRowOutcome {
                row_clicked: true,
                artist_clicked: true,
                play_next_clicked: true,
                enqueue_clicked: true,
                copy_url_clicked: true,
                like_clicked: true,
            },
            &t2,
            &list,
            1,
            &mut actions,
        );

        assert_eq!(actions.set_queue_and_play, Some((list, 1)));
        assert_eq!(
            actions.open_artist_by_name,
            Some(("Artist".to_string(), "https://soundcloud.com/test/track-2".to_string()))
        );
        assert_eq!(actions.play_next.as_ref().map(|t| t.id), Some(2));
        assert_eq!(actions.enqueue.as_ref().map(|t| t.id), Some(2));
        assert_eq!(
            actions.copy_url.as_deref(),
            Some("https://soundcloud.com/test/track-2")
        );
        assert_eq!(actions.toggle_like.as_ref().map(|t| t.id), Some(2));
    }

    #[test]
    fn visible_rows_range_virtualizes_long_track_lists() {
        let clip = Rect::from_min_max(pos2(0.0, 560.0), pos2(800.0, 960.0));
        let (first, last) = visible_rows_range(500, 0.0, 56.0, clip);
        assert_eq!(first, 8);
        assert_eq!(last, 20);
        assert!(last - first < 20, "must skip offscreen rows");
    }

    #[test]
    fn render_track_list_handles_empty_and_populated_without_panicking() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let liked = HashSet::from([1_u64]);
        let tracks = vec![sample_track(1), sample_track(2)];

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut actions = ViewsActions::default();
                render_track_list(
                    ui,
                    &theme,
                    &tracks,
                    Some(1),
                    true,
                    &liked,
                    &mut artwork,
                    "test_scroll",
                    &mut actions,
                );
                render_track_list(
                    ui,
                    &theme,
                    &[],
                    None,
                    false,
                    &liked,
                    &mut artwork,
                    "test_empty",
                    &mut actions,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn adjacent_row_pills_never_overlap() {
        const { assert!(TRACK_ROW_HEIGHT == 56.0) };
        const { assert!(TRACK_ROW_GAP == 4.0) };
        let stride = TRACK_ROW_HEIGHT + TRACK_ROW_GAP;
        let row_a = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, TRACK_ROW_HEIGHT));
        let row_b = Rect::from_min_size(pos2(0.0, stride), vec2(600.0, TRACK_ROW_HEIGHT));
        let pill_a = row_pill_rect(row_a);
        let pill_b = row_pill_rect(row_b);
        assert!(
            pill_b.top() - pill_a.bottom() >= 4.0 - 1e-4,
            "adjacent row pills must keep >=4px visual gap: a.bottom={} vs b.top={}",
            pill_a.bottom(),
            pill_b.top()
        );
    }

    #[test]
    fn track_row_rest_is_transparent_and_active_or_hovered_uses_white_alpha_14px_pill() {
        assert_eq!(row_pill_fill(false, 0.0), None);
        assert_eq!(
            row_pill_fill(false, 1.0),
            Some(Color32::from_white_alpha((0.07 * 255.0) as u8))
        );
        assert_eq!(
            row_pill_fill(true, 0.0),
            Some(Color32::from_white_alpha((0.07 * 255.0) as u8))
        );
        assert_eq!(
            row_pill_fill(true, 1.0),
            Some(Color32::from_white_alpha((0.12 * 255.0) as u8))
        );

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));

        // Frame with 1 inactive unhovered row + 1 active unhovered row (pointer offscreen).
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_clickable_track_row(
                            ui,
                            &theme,
                            &mut artwork,
                            "rest_row",
                            "Resting Track",
                            "Artist A",
                            180_000,
                            None,
                            false,
                            false,
                            false,
                        );
                        ui.add_space(TRACK_ROW_GAP);
                        let _ = render_clickable_track_row(
                            ui,
                            &theme,
                            &mut artwork,
                            "active_row",
                            "Active Track",
                            "Artist B",
                            200_000,
                            None,
                            true,
                            false,
                            false,
                        );
                    });
            },
        );

        let pill_rects: Vec<&egui::epaint::RectShape> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(ROW_PILL_RADIUS)
                        && r.rect.width() > 400.0 =>
                {
                    Some(r)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            pill_rects.len(),
            1,
            "resting row must stay 100% transparent; only active row may emit a 14px pill rect"
        );
        assert_eq!(
            pill_rects[0].fill,
            Color32::from_white_alpha((0.07 * 255.0) as u8)
        );
    }
}
