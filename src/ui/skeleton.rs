use std::time::Duration;

use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Id, Layout, Rect, RichText, Sense, Ui, UiBuilder,
    pos2, vec2,
};

use crate::ui::icons;
use crate::ui::theme::{BongTheme, display_font_id};

const SKELETON_REPAINT_INTERVAL: Duration = Duration::from_millis(33);
const SHELF_ANIM_REPAINT_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Default)]
struct ShelfScrollMeta {
    offset_x: f32,
    max_scroll_x: f32,
    viewport_w: f32,
    target_x: Option<f32>,
    last_anim_at: Option<f64>,
}

fn shelf_meta_id(shelf_id: &str) -> Id {
    Id::new(("bong_horizontal_shelf_meta", shelf_id))
}

pub fn shelf_is_overflowing(ctx: &egui::Context, shelf_id: &str) -> bool {
    ctx.data(|d| d.get_temp::<ShelfScrollMeta>(shelf_meta_id(shelf_id)))
        .is_some_and(|m| m.max_scroll_x > 1.0)
}

/// Renders subtle `<` and `>` circular vector stepper buttons (`ytm-rs` parity)
/// flush-aligned inside a `Layout::right_to_left(Align::Center)` header container.
pub fn render_shelf_steppers(ui: &mut Ui, theme: &BongTheme, shelf_id: &str) {
    let meta_id = shelf_meta_id(shelf_id);
    let mut meta = ui
        .ctx()
        .data(|d| d.get_temp::<ShelfScrollMeta>(meta_id))
        .unwrap_or_default();

    let effective_x = meta.target_x.unwrap_or(meta.offset_x);
    let can_left = effective_x > 1.0;
    let can_right = meta.max_scroll_x > 1.0 && effective_x < meta.max_scroll_x - 1.0;
    let now = ui.input(|i| i.time);

    ui.spacing_mut().item_spacing.x = 6.0;
    // In `right_to_left`, `>` is placed first at the far right, then `<` to its left.
    if stepper_circle_button(ui, theme, true, can_right, "Cuộn sang phải") {
        let step = (meta.viewport_w * 0.72).max(240.0);
        meta.target_x = Some((effective_x + step).clamp(0.0, meta.max_scroll_x));
        meta.last_anim_at = Some(now);
        ui.ctx().data_mut(|d| d.insert_temp(meta_id, meta));
        ui.ctx().request_repaint_after(SHELF_ANIM_REPAINT_INTERVAL);
    }
    if stepper_circle_button(ui, theme, false, can_left, "Cuộn sang trái") {
        let step = (meta.viewport_w * 0.72).max(240.0);
        meta.target_x = Some((effective_x - step).clamp(0.0, meta.max_scroll_x));
        meta.last_anim_at = Some(now);
        ui.ctx().data_mut(|d| d.insert_temp(meta_id, meta));
        ui.ctx().request_repaint_after(SHELF_ANIM_REPAINT_INTERVAL);
    }
}

fn stepper_circle_button(
    ui: &mut Ui,
    theme: &BongTheme,
    pointing_right: bool,
    enabled: bool,
    tooltip: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(28.0, 28.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let bg = if !enabled {
        theme
            .panel_fill(theme.surface_container_low)
            .gamma_multiply(0.55)
    } else if hovered {
        theme.secondary_container
    } else {
        theme.panel_fill(theme.surface_container_high)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(14), bg);

    let fg = if !enabled {
        theme.on_surface_variant.gamma_multiply(0.36)
    } else if hovered {
        theme.on_secondary_container
    } else {
        theme.on_surface_variant
    };
    icons::paint_chevron_left_right_icon(ui.painter(), rect.center(), 14.0, pointing_right, fg);

    if enabled {
        resp.on_hover_text(tooltip).clicked()
    } else {
        false
    }
}

/// Renders a shelf section header with title on the left and `< >` stepper buttons on the right.
pub fn render_shelf_header(
    ui: &mut Ui,
    theme: &BongTheme,
    title: &str,
    shelf_id: &str,
    show_steppers: bool,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(display_font_id(18.0))
                .color(theme.on_surface),
        );
        if show_steppers {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_shelf_steppers(ui, theme, shelf_id);
            });
        }
    });
}

/// Computes `(visible_whole_cards, viewport_width)` so a horizontal card shelf never slices
/// its rightmost card in half (`ytm-rs` parity).
pub fn whole_card_shelf_viewport(full_width: f32, card_width: f32, gap: f32) -> (usize, f32) {
    let full = full_width.max(card_width);
    let step = (card_width + gap).max(1.0);
    let visible = (((full + gap) / step) + 1e-3).floor().max(1.0);
    let viewport = (visible * step - gap).min(full);
    (visible as usize, viewport)
}

/// Renders a horizontal card shelf clamped to fit ONLY whole cards (never slicing the
/// rightmost card in half), with hidden scrollbars, drag-to-scroll, and `< >` steppers.
pub fn render_card_shelf(
    ui: &mut Ui,
    shelf_id: &str,
    card_width: f32,
    gap: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let (_, viewport_w) = whole_card_shelf_viewport(ui.available_width(), card_width, gap);
    ui.allocate_ui_with_layout(
        vec2(viewport_w, 0.0),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_max_width(viewport_w);
            render_horizontal_shelf(ui, shelf_id, add_contents);
        },
    );
}

/// Renders a horizontal shelf with hidden scrollbars, smooth pointer drag-to-scroll,
/// and animated `< >` stepper support that settles cleanly to `0 Hz` idle.
pub fn render_horizontal_shelf(
    ui: &mut Ui,
    shelf_id: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let meta_id = shelf_meta_id(shelf_id);
    let mut meta = ui
        .ctx()
        .data(|d| d.get_temp::<ShelfScrollMeta>(meta_id))
        .unwrap_or_default();

    let manual_interrupt = ui.input(|i| {
        i.pointer.primary_down() || i.smooth_scroll_delta.x.abs() > 0.1
    });
    if manual_interrupt {
        meta.target_x = None;
        meta.last_anim_at = None;
    }

    let mut override_x: Option<f32> = None;
    if let Some(target_x) = meta.target_x {
        let now = ui.input(|i| i.time);
        let dt = meta
            .last_anim_at
            .map(|prev| (now - prev).clamp(0.004, 0.05) as f32)
            .unwrap_or(0.016);
        let alpha = 1.0 - (-15.0 * dt).exp();
        let next_x = meta.offset_x + (target_x - meta.offset_x) * alpha;
        if (target_x - next_x).abs() <= 0.75 {
            override_x = Some(target_x);
            meta.target_x = None;
            meta.last_anim_at = None;
        } else {
            override_x = Some(next_x);
            meta.last_anim_at = Some(now);
            ui.ctx().request_repaint_after(SHELF_ANIM_REPAINT_INTERVAL);
        }
    }

    let mut area = egui::ScrollArea::horizontal()
        .id_salt(shelf_id)
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .drag_to_scroll(true)
        .auto_shrink([false, true]);
    if let Some(x) = override_x {
        area = area.horizontal_scroll_offset(x);
    }

    let out = area.show(ui, add_contents);
    let new_max = (out.content_size.x - out.inner_rect.width()).max(0.0);
    let was_overflowing = meta.max_scroll_x > 1.0;
    let now_overflowing = new_max > 1.0;

    meta.offset_x = out.state.offset.x.clamp(0.0, new_max);
    meta.max_scroll_x = new_max;
    meta.viewport_w = out.inner_rect.width().max(1.0);
    if let Some(target) = meta.target_x {
        if (meta.offset_x - target).abs() <= 0.75 || new_max <= 1.0 {
            meta.target_x = None;
            meta.last_anim_at = None;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(meta_id, meta));

    if was_overflowing != now_overflowing {
        ui.ctx().request_repaint_after(SHELF_ANIM_REPAINT_INTERVAL);
    }
}

fn pulse_tonal_color(ui: &Ui, theme: &BongTheme, phase_shift: f32, soft: bool) -> Color32 {
    let t = ui.input(|i| i.time) as f32;
    let wave = ((t * 2.8 - phase_shift).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
    let low = if soft {
        theme.panel_fill(theme.surface_container_low)
    } else {
        theme.panel_fill(theme.surface_container)
    };
    let high = if soft {
        theme.panel_fill(theme.surface_container_high)
    } else {
        theme.panel_fill(theme.surface_container_highest)
    };
    let k = if soft { wave * 0.65 } else { wave * 0.88 };
    let inv = 1.0 - k;
    Color32::from_rgba_premultiplied(
        (f32::from(low.r()) * inv + f32::from(high.r()) * k).round() as u8,
        (f32::from(low.g()) * inv + f32::from(high.g()) * k).round() as u8,
        (f32::from(low.b()) * inv + f32::from(high.b()) * k).round() as u8,
        (f32::from(low.a()) * inv + f32::from(high.a()) * k).round() as u8,
    )
}

fn schedule_loading_shimmer(ui: &Ui) {
    ui.ctx().request_repaint_after(SKELETON_REPAINT_INTERVAL);
}

/// Square-card horizontal shelf skeleton matching `Nghe gần đây` (`156x216`) and
/// `Album & Playlist` (`142x212`) card geometries, clamped to whole cards.
pub fn render_skeleton_square_card_shelf(
    ui: &mut Ui,
    theme: &BongTheme,
    card_w: f32,
    card_h: f32,
    art_dim: f32,
    max_cards: usize,
) {
    schedule_loading_shimmer(ui);
    let gap = 12.0_f32;
    let (whole_count, _) = whole_card_shelf_viewport(ui.available_width(), card_w, gap);
    let fit_count = whole_count.clamp(1, max_cards);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for idx in 0..fit_count {
            let phase = idx as f32 * 0.42;
            let (card_rect, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
            let pad_x = ((card_w - art_dim) * 0.5).max(4.0);
            let art_rect = Rect::from_min_size(
                pos2(card_rect.left() + pad_x, card_rect.top() + 4.0),
                vec2(art_dim, art_dim),
            );
            let p = ui.painter();
            p.rect_filled(
                art_rect,
                CornerRadius::same(14),
                pulse_tonal_color(ui, theme, phase, false),
            );

            let title_w = art_dim * if idx % 2 == 0 { 0.78 } else { 0.64 };
            let title_rect = Rect::from_min_size(
                pos2(art_rect.left(), art_rect.bottom() + 10.0),
                vec2(title_w, 12.0),
            );
            p.rect_filled(
                title_rect,
                CornerRadius::same(6),
                pulse_tonal_color(ui, theme, phase + 0.2, false),
            );

            let sub_w = art_dim * if idx % 2 == 0 { 0.52 } else { 0.44 };
            let sub_rect = Rect::from_min_size(
                pos2(art_rect.left(), title_rect.bottom() + 7.0),
                vec2(sub_w, 10.0),
            );
            p.rect_filled(
                sub_rect,
                CornerRadius::same(5),
                pulse_tonal_color(ui, theme, phase + 0.35, true),
            );
        }
    });
}

/// Circular artist avatar shelf skeleton matching `Nghệ sĩ` (`124x168`, `96x96` circle).
pub fn render_skeleton_artist_shelf(ui: &mut Ui, theme: &BongTheme, max_cards: usize) {
    schedule_loading_shimmer(ui);
    let card_w = 124.0_f32;
    let card_h = 168.0_f32;
    let gap = 12.0_f32;
    let (whole_count, _) = whole_card_shelf_viewport(ui.available_width(), card_w, gap);
    let fit_count = whole_count.clamp(1, max_cards);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for idx in 0..fit_count {
            let phase = idx as f32 * 0.38;
            let (card_rect, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
            let avatar_center = pos2(card_rect.center().x, card_rect.top() + 58.0);
            let p = ui.painter();
            p.circle_filled(
                avatar_center,
                48.0,
                pulse_tonal_color(ui, theme, phase, false),
            );

            let name_w = if idx % 2 == 0 { 78.0 } else { 64.0 };
            let name_rect = Rect::from_center_size(
                pos2(card_rect.center().x, card_rect.top() + 120.0),
                vec2(name_w, 12.0),
            );
            p.rect_filled(
                name_rect,
                CornerRadius::same(6),
                pulse_tonal_color(ui, theme, phase + 0.18, false),
            );

            let meta_rect = Rect::from_center_size(
                pos2(card_rect.center().x, card_rect.top() + 138.0),
                vec2(52.0, 9.5),
            );
            p.rect_filled(
                meta_rect,
                CornerRadius::same(5),
                pulse_tonal_color(ui, theme, phase + 0.32, true),
            );
        }
    });
}

/// Responsive 1/2/3-column `56px` compact track grid skeleton matching `Gợi ý theo vibe`.
pub fn render_skeleton_track_grid(ui: &mut Ui, theme: &BongTheme, rows: usize) {
    schedule_loading_shimmer(ui);
    let avail_w = ui.available_width();
    let gap = 10.0_f32;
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

    for r in 0..rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in 0..cols {
                let idx = r * cols + c;
                let phase = idx as f32 * 0.32;
                let (tile_rect, _) = ui.allocate_exact_size(vec2(tile_w, 56.0), Sense::hover());
                let p = ui.painter();
                let art_rect = Rect::from_min_size(
                    pos2(tile_rect.left() + 10.0, tile_rect.center().y - 23.0),
                    vec2(46.0, 46.0),
                );
                p.rect_filled(
                    art_rect,
                    CornerRadius::same(8),
                    pulse_tonal_color(ui, theme, phase, false),
                );

                let text_avail = (tile_rect.right() - art_rect.right() - 28.0).max(72.0);
                let title_ratio = [0.74_f32, 0.60, 0.82, 0.66][idx % 4];
                let sub_ratio = [0.44_f32, 0.52, 0.38, 0.48][idx % 4];
                let title_rect = Rect::from_min_size(
                    pos2(art_rect.right() + 10.0, tile_rect.center().y - 13.0),
                    vec2(text_avail * title_ratio, 11.5),
                );
                let sub_rect = Rect::from_min_size(
                    pos2(art_rect.right() + 10.0, tile_rect.center().y + 4.0),
                    vec2(text_avail * sub_ratio, 9.5),
                );
                p.rect_filled(
                    title_rect,
                    CornerRadius::same(6),
                    pulse_tonal_color(ui, theme, phase + 0.16, false),
                );
                p.rect_filled(
                    sub_rect,
                    CornerRadius::same(5),
                    pulse_tonal_color(ui, theme, phase + 0.30, true),
                );
            }
        });
        ui.add_space(4.0);
    }
}

/// Track row list skeleton matching `54px` borderless track rows (`Khám phá`, `Tìm kiếm`, details).
pub fn render_skeleton_track_rows(ui: &mut Ui, theme: &BongTheme, count: usize) {
    schedule_loading_shimmer(ui);
    let row_w = ui.available_width().max(180.0);
    ui.spacing_mut().item_spacing.y = 2.0;

    for idx in 0..count {
        let phase = idx as f32 * 0.28;
        let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::hover());
        let p = ui.painter();
        let art_rect = Rect::from_min_size(
            pos2(row_rect.left() + 10.0, row_rect.center().y - 21.0),
            vec2(42.0, 42.0),
        );
        p.rect_filled(
            art_rect,
            CornerRadius::same(8),
            pulse_tonal_color(ui, theme, phase, false),
        );

        let text_span = (row_rect.width() - 150.0).max(80.0);
        let title_ratio = [0.44_f32, 0.58, 0.37, 0.51][idx % 4];
        let artist_ratio = [0.24_f32, 0.31, 0.20, 0.28][idx % 4];
        let title_rect = Rect::from_min_size(
            pos2(art_rect.right() + 10.0, row_rect.center().y - 13.0),
            vec2(text_span * title_ratio, 12.0),
        );
        let artist_rect = Rect::from_min_size(
            pos2(art_rect.right() + 10.0, row_rect.center().y + 4.0),
            vec2(text_span * artist_ratio, 10.0),
        );
        p.rect_filled(
            title_rect,
            CornerRadius::same(6),
            pulse_tonal_color(ui, theme, phase + 0.15, false),
        );
        p.rect_filled(
            artist_rect,
            CornerRadius::same(5),
            pulse_tonal_color(ui, theme, phase + 0.28, true),
        );

        if row_rect.width() >= 280.0 {
            let dur_rect = Rect::from_min_size(
                pos2(row_rect.right() - 52.0, row_rect.center().y - 5.5),
                vec2(38.0, 11.0),
            );
            p.rect_filled(
                dur_rect,
                CornerRadius::same(5),
                pulse_tonal_color(ui, theme, phase + 0.35, true),
            );
        }
    }
}

/// Full unified `Tìm kiếm` (`search_all`) skeleton: Top Result hero + Top 4 featured rows +
/// circular `Nghệ sĩ` shelf + square `Album & Playlist` shelf.
pub fn render_skeleton_unified_search(ui: &mut Ui, theme: &BongTheme) {
    schedule_loading_shimmer(ui);
    let avail_w = ui.available_width();
    let split = avail_w >= 680.0;
    let gap = 14.0_f32;

    let render_hero_card = |ui: &mut Ui, width: f32| {
        ui.label(
            RichText::new("Kết quả hàng đầu")
                .font(display_font_id(18.0))
                .color(theme.on_surface),
        );
        ui.add_space(8.0);
        let (card_rect, _) = ui.allocate_exact_size(vec2(width, 196.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(
            card_rect,
            CornerRadius::same(18),
            theme.panel_fill(theme.surface_container_low),
        );
        let inner = card_rect.shrink2(vec2(16.0, 14.0));
        let art_rect = Rect::from_min_size(inner.min, vec2(88.0, 88.0));
        p.rect_filled(
            art_rect,
            CornerRadius::same(14),
            pulse_tonal_color(ui, theme, 0.0, false),
        );
        let title_rect = Rect::from_min_size(
            pos2(inner.left(), art_rect.bottom() + 10.0),
            vec2((inner.width() * 0.64).max(110.0), 15.0),
        );
        let sub_rect = Rect::from_min_size(
            pos2(inner.left(), title_rect.bottom() + 7.0),
            vec2((inner.width() * 0.42).max(80.0), 11.0),
        );
        let pill_rect = Rect::from_min_size(
            pos2(inner.left(), sub_rect.bottom() + 10.0),
            vec2(96.0, 26.0),
        );
        p.rect_filled(
            title_rect,
            CornerRadius::same(7),
            pulse_tonal_color(ui, theme, 0.18, false),
        );
        p.rect_filled(
            sub_rect,
            CornerRadius::same(5),
            pulse_tonal_color(ui, theme, 0.30, true),
        );
        p.rect_filled(
            pill_rect,
            CornerRadius::same(13),
            pulse_tonal_color(ui, theme, 0.42, false),
        );
    };

    if split {
        let left_w = ((avail_w - gap) * 0.42).floor().max(260.0);
        let right_w = (avail_w - gap - left_w).max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                vec2(left_w, 232.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    render_hero_card(ui, left_w);
                },
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                vec2(right_w, 232.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    ui.label(
                        RichText::new("Bài hát nổi bật")
                            .font(display_font_id(18.0))
                            .color(theme.on_surface),
                    );
                    ui.add_space(6.0);
                    let row_area = Rect::from_min_size(ui.cursor().min, vec2(right_w, 204.0));
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(row_area)
                            .layout(Layout::top_down(Align::Min)),
                        |ui| {
                            render_skeleton_track_rows(ui, theme, 3);
                        },
                    );
                },
            );
        });
    } else {
        render_hero_card(ui, avail_w);
        ui.add_space(16.0);
        ui.label(
            RichText::new("Bài hát nổi bật")
                .font(display_font_id(18.0))
                .color(theme.on_surface),
        );
        ui.add_space(6.0);
        render_skeleton_track_rows(ui, theme, 4);
    }

    ui.add_space(18.0);
    ui.label(
        RichText::new("Nghệ sĩ")
            .font(display_font_id(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);
    render_skeleton_artist_shelf(ui, theme, 6);

    ui.add_space(18.0);
    ui.label(
        RichText::new("Album & Playlist")
            .font(display_font_id(18.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);
    render_skeleton_square_card_shelf(ui, theme, 142.0, 204.0, 128.0, 6);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn horizontal_shelf_steppers_scroll_smoothly_and_settle_to_zero_hz() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::M3eTonal);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(500.0, 300.0));
        let shelf_id = "test_shelf";

        // Pass 1 & 2: populate an overflowing 1200px horizontal shelf inside 500px viewport.
        for t in [0.0, 0.02] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Shelf", shelf_id, true);
                        render_horizontal_shelf(ui, shelf_id, |ui| {
                            ui.horizontal(|ui| {
                                for _ in 0..10 {
                                    ui.allocate_exact_size(vec2(140.0, 80.0), Sense::click());
                                }
                            });
                        });
                    });
                },
            );
        }

        assert!(shelf_is_overflowing(&ctx, shelf_id));

        // Settled overflowing shelf must request 0 Hz repaints (Duration::MAX).
        let idle_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.05),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_shelf_header(ui, &theme, "Shelf", shelf_id, true);
                    render_horizontal_shelf(ui, shelf_id, |ui| {
                        ui.horizontal(|ui| {
                            for _ in 0..10 {
                                ui.allocate_exact_size(vec2(140.0, 80.0), Sense::click());
                            }
                        });
                    });
                });
            },
        );
        assert_eq!(
            idle_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Locate the top-right `>` stepper button (rightmost 28x28 r=14 circle) and click it.
        let right_btn_center = idle_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.corner_radius == CornerRadius::same(14) => {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("right stepper button shape must be emitted");

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.08),
                events: vec![
                    egui::Event::PointerMoved(right_btn_center),
                    egui::Event::PointerButton {
                        pos: right_btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: right_btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_shelf_header(ui, &theme, "Shelf", shelf_id, true);
                    render_horizontal_shelf(ui, shelf_id, |ui| {
                        ui.horizontal(|ui| {
                            for _ in 0..10 {
                                ui.allocate_exact_size(vec2(140.0, 80.0), Sense::click());
                            }
                        });
                    });
                });
            },
        );

        // Advance animation frames until smooth step-scroll settles back to 0 Hz.
        let mut settled_out = egui::FullOutput::default();
        for step_i in 1..=25 {
            settled_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.08 + step_i as f64 * 0.04),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Shelf", shelf_id, true);
                        render_horizontal_shelf(ui, shelf_id, |ui| {
                            ui.horizontal(|ui| {
                                for _ in 0..10 {
                                    ui.allocate_exact_size(vec2(140.0, 80.0), Sense::click());
                                }
                            });
                        });
                    });
                },
            );
        }

        let scrolled_x = ctx
            .data(|d| d.get_temp::<ShelfScrollMeta>(shelf_meta_id(shelf_id)))
            .map(|m| m.offset_x)
            .unwrap_or(0.0);
        assert!(
            scrolled_x > 200.0,
            "clicking `>` stepper must smoothly step-scroll right, got offset_x={scrolled_x}"
        );
        assert_eq!(
            settled_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled horizontal shelf must return to 0 Hz idle"
        );
    }

    #[test]
    fn whole_card_shelf_viewport_never_slices_rightmost_card() {
        let card_w = 156.0_f32;
        let gap = 12.0_f32;
        let step = card_w + gap;

        // 720px holds 4 whole cards (4 * 168 - 12 = 660px), never 4.35 cards.
        let (vis_720, vp_720) = whole_card_shelf_viewport(720.0, card_w, gap);
        assert_eq!(vis_720, 4);
        assert!((vp_720 - (4.0 * step - gap)).abs() < 0.01);
        assert!(vp_720 <= 720.0);

        // Exact fit boundary (3 * 168 - 12 = 492px) must fit all 3 cards cleanly.
        let (vis_492, vp_492) = whole_card_shelf_viewport(492.0, card_w, gap);
        assert_eq!(vis_492, 3);
        assert!((vp_492 - 492.0).abs() < 0.01);

        // Narrow viewport still shows at least 1 whole card.
        let (vis_100, vp_100) = whole_card_shelf_viewport(100.0, card_w, gap);
        assert_eq!(vis_100, 1);
        assert!((vp_100 - card_w).abs() < 0.01);
    }

    #[test]
    fn skeleton_placeholders_pulse_only_while_loading_and_stop_at_zero_hz() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(960.0, 720.0));

        // While loading: skeleton schedules gentle pulse repaint (~33ms) and emits shapes.
        let loading_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.1),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_skeleton_unified_search(ui, &theme);
                    render_skeleton_track_grid(ui, &theme, 2);
                });
            },
        );
        assert!(
            loading_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(50)
        );
        assert!(!loading_out.shapes.is_empty());

        // Once loaded (`is_loading == false`): zero skeleton calls -> strict 0 Hz (Duration::MAX).
        let loaded_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.5),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label("Đã tải xong");
                });
            },
        );
        assert_eq!(
            loaded_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
    }
}
