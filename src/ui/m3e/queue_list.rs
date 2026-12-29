//! Single source of truth for Material 3 Expressive (M3E) queue lists.
//!
//! Shared across:
//! - Vibe `Up Next` / `Liked` card (`bento.rs`)
//! - Global Queue Drawer (`shell.rs`)
//! - Focus View `Up Next` / `Related` panel (`focus.rs`)

use std::time::Duration;

use bong::models::Track;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Id, Layout, Rect, Response, RichText, Sense, Ui,
    UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::queue::{child_no_advance, paint_scroll_edge_fades_rounded};
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::color::unorm_tint;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{font_mono_bold, render_artist_link};
use crate::ui::m3e::shapes::paint_rounded_artwork;
use crate::ui::m3e::shell::{font_body, font_semibold};
use crate::ui::state::format_duration_ms;

pub const QUEUE_ROW_H: f32 = 54.0;
pub const QUEUE_ROW_GAP: f32 = 2.0;
/// Dedicated right gutter reserving space for the vertical scrollbar thumb outside rows & `×`.
pub const QUEUE_SCROLLBAR_GUTTER: f32 = 10.0;
pub const QUEUE_EDGE_FADE_H: f32 = 34.0;
pub const QUEUE_LIST_TOP_PAD: f32 = 12.0;
pub const QUEUE_LIST_BOTTOM_PAD: f32 = 16.0;
/// Harmonious medium radius for active queue rows (never a full pill).
pub const QUEUE_ACTIVE_ROW_RADIUS: u8 = 12;
/// Throttled ~15 fps equalizer repaint cadence while playing and visible.
pub const QUEUE_EQ_REPAINT_MS: u64 = 66;

/// Grouped segmented corner rounding: outer ends `16 px`, inner seams `4 px`, active row `12 px`.
#[inline]
pub fn queue_row_rounding(index: usize, count: usize, active: bool) -> CornerRadius {
    if active {
        return CornerRadius::same(QUEUE_ACTIVE_ROW_RADIUS);
    }
    let top = if index == 0 { 16 } else { 4 };
    let bottom = if index + 1 == count { 16 } else { 4 };
    CornerRadius {
        nw: top,
        ne: top,
        sw: bottom,
        se: bottom,
    }
}

/// Shared tonal hierarchy for Vibe, Global, and Focus queue rows.
///
/// Inactive rows stay strictly transparent (`0%` overlay) so they never look artificially hovered.
#[inline]
pub fn queue_row_colors(
    palette: &M3ePalette,
    active: bool,
    hovered: bool,
) -> (Color32, Color32, Color32) {
    if active {
        (
            palette.primary_container,
            palette.on_primary_container,
            palette.on_primary_container,
        )
    } else if hovered {
        (
            palette.surface_container_high,
            palette.on_surface,
            palette.on_surface_variant,
        )
    } else {
        (
            Color32::TRANSPARENT,
            palette.on_surface,
            palette.on_surface_variant,
        )
    }
}

/// Width available to queue rows after reserving the right scrollbar gutter.
#[inline]
pub fn queue_row_width_for_scroll(avail_w: f32) -> f32 {
    (avail_w - QUEUE_SCROLLBAR_GUTTER).max(40.0)
}

/// Partitions a scroll viewport row band into `(row_rect, scrollbar_gutter_rect)`.
#[cfg(test)]
#[inline]
pub fn queue_row_and_gutter_rects(scroll_inner_rect: Rect, row_top: f32, row_h: f32) -> (Rect, Rect) {
    let split_x = (scroll_inner_rect.right() - QUEUE_SCROLLBAR_GUTTER)
        .max(scroll_inner_rect.left() + 40.0)
        .min(scroll_inner_rect.right());
    let row_rect = Rect::from_min_max(
        pos2(scroll_inner_rect.left(), row_top),
        pos2(split_x, row_top + row_h),
    );
    let gutter_rect = Rect::from_min_max(
        pos2(split_x, row_top),
        pos2(scroll_inner_rect.right(), row_top + row_h),
    );
    (row_rect, gutter_rect)
}

/// Interactive rect for the hover-revealed `×` remove control strictly inside `row_rect`.
#[inline]
pub fn queue_row_remove_rect(row_rect: Rect) -> Rect {
    Rect::from_center_size(
        pos2(row_rect.right() - 21.0, row_rect.center().y),
        vec2(24.0, 24.0),
    )
}

/// Allocates non-overlapping click and optional remove responses for a queue row.
pub fn queue_row_responses(
    ui: &Ui,
    row_rect: Rect,
    id: Id,
    active: bool,
    interactive: bool,
) -> (Response, Option<Response>) {
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let remove = (!active).then(|| {
        let resp = ui.interact(queue_row_remove_rect(row_rect), id.with("remove"), sense);
        if interactive {
            resp.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            resp
        }
    });
    let mut click_rect = row_rect;
    if let Some(ref rm) = remove {
        click_rect.max.x = (rm.rect.left() - 4.0).max(row_rect.left() + 12.0);
    }
    let row = ui.interact(click_rect, id, sense);
    let row = if interactive {
        row.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        row
    };
    (row, remove)
}

#[derive(Clone, Copy)]
pub(super) struct QueueScrollFade {
    fill: Color32,
    radius: CornerRadius,
    pub(super) height: f32,
}

impl QueueScrollFade {
    pub(super) fn new(fill: Color32, radius: CornerRadius) -> Self {
        Self { fill, radius, height: QUEUE_EDGE_FADE_H }
    }
}

/// Shared vertical scroll wrapper with separated right scrollbar gutter, clean `clip_rect_margin`,
/// trailing bottom inner padding (`>= 12px`), and rounded scroll-edge seals.
pub(super) fn queue_scroll_area(
    ui: &mut Ui,
    id: &str,
    fade: QueueScrollFade,
    top_pad: f32,
    interactive: bool,
    render_rows: impl FnOnce(&mut Ui, f32),
) {
    // Leave room for the fade's outward seal inside the parent's clip.
    let max_height = ui.available_height().min(ui.clip_rect().bottom() - ui.cursor().top() - 2.0);
    let clip_margin = ui.visuals().clip_rect_margin;
    ui.visuals_mut().clip_rect_margin = 0.0;
    let scroll = egui::ScrollArea::vertical()
        .id_salt(id)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .auto_shrink([false, false])
        .max_height(max_height.max(0.0))
        .enable_scrolling(interactive)
        .show(ui, |ui| {
            if top_pad > 0.0 {
                ui.add_space(top_pad);
            }
            ui.spacing_mut().item_spacing.y = QUEUE_ROW_GAP;
            let row_w = queue_row_width_for_scroll(ui.available_width());
            render_rows(ui, row_w);
            // Trailing inner padding stays >= 12px after subtracting the last row's gap.
            let bottom_pad = (QUEUE_LIST_BOTTOM_PAD - QUEUE_ROW_GAP).max(12.0);
            ui.add_space(bottom_pad);
        });
    ui.visuals_mut().clip_rect_margin = clip_margin;
    paint_scroll_edge_fades_rounded(
        ui.painter(),
        scroll.inner_rect,
        fade.fill,
        fade.height,
        scroll.state.offset.y > 1.0,
        scroll.state.offset.y + scroll.inner_rect.height() < scroll.content_size.y - 1.0,
        fade.radius,
    );
}

/// Paints the active-row thumbnail playback indicator.
///
/// Requests a throttled `66 ms` repaint ONLY when playing, visible, non-transparent, and the
/// window is active (never when paused, occluded/minimized, or scrolled off-screen).
pub fn paint_queue_playback_marker(
    ui: &Ui,
    thumb_rect: Rect,
    is_playing: bool,
    window_active: bool,
    palette: &M3ePalette,
    alpha: f32,
) -> bool {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 || !ui.is_rect_visible(thumb_rect) {
        return false;
    }
    let center = thumb_rect.center();
    let ink = unorm_tint(palette.on_primary_container, alpha);
    ui.painter()
        .circle_filled(center, 13.0, unorm_tint(palette.primary_container, alpha));
    if !is_playing {
        paint_icon(ui.painter(), IconKey::MusicNote, center, 15.0, ink);
        return false;
    }

    let time = ui.input(|i| i.time) as f32;
    for (x, rate, phase) in [(-5.0, 4.1, 0.0), (0.0, 3.3, 1.9), (5.0, 4.7, 3.7)] {
        let height = 9.0 + 4.5 * (time * rate + phase).sin();
        let rect = Rect::from_min_size(
            pos2(center.x + x - 1.5, center.y + 7.0 - height),
            vec2(3.0, height),
        );
        ui.painter().rect_filled(rect, 1.5, ink);
    }
    if window_active {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(QUEUE_EQ_REPAINT_MS));
        true
    } else {
        false
    }
}

/// Unified queue row painter used by Vibe `Up Next`/`Liked`, Global Queue Drawer, and Focus Queue.
///
/// Returns `true` when the optional inline artist link was clicked.
#[allow(clippy::too_many_arguments)]
pub fn paint_queue_track_row(
    ui: &mut Ui,
    row_rect: Rect,
    track: &Track,
    is_active: bool,
    hovered: bool,
    rounding: CornerRadius,
    remove_resp: Option<&Response>,
    is_playing: bool,
    window_active: bool,
    artist_link: bool,
    alpha: f32,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
    id: Id,
) -> bool {
    let alpha = alpha.clamp(0.0, 1.0);
    if !ui.is_rect_visible(row_rect) || alpha <= 0.01 {
        return false;
    }
    let (row_bg, title_fg_raw, sub_fg_raw) = queue_row_colors(palette, is_active, hovered);
    if row_bg.a() > 0 {
        ui.painter()
            .rect_filled(row_rect, rounding, unorm_tint(row_bg, alpha));
    }
    let title_fg = unorm_tint(title_fg_raw, alpha);
    let sub_fg = unorm_tint(sub_fg_raw, alpha);

    let thumb_rounding = CornerRadius::same(8);
    let thumb_rect = Rect::from_center_size(
        pos2(row_rect.left() + 27.0, row_rect.center().y),
        vec2(40.0, 40.0),
    );
    let tex_id = track
        .artwork_url
        .as_deref()
        .and_then(|u| artwork.get_or_request(ui.ctx(), u));
    paint_rounded_artwork(
        ui.painter(),
        thumb_rect,
        thumb_rounding,
        tex_id,
        unorm_tint(palette.surface_container_highest, alpha),
        unorm_tint(Color32::WHITE, alpha),
    );
    if tex_id.is_none() {
        paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            thumb_rect.center(),
            15.0,
            unorm_tint(palette.on_surface_variant, alpha),
        );
    }
    if is_active {
        let _ = paint_queue_playback_marker(ui, thumb_rect, is_playing, window_active, palette, alpha);
    }

    let dur_right = row_rect.right() - 16.0;
    let dur_str = format_duration_ms(track.duration_ms);
    let dur_galley = ui
        .painter()
        .layout_no_wrap(dur_str, font_mono_bold(ui.ctx(), 11.5), sub_fg);
    let remove_left = remove_resp.map_or(dur_right, |r| r.rect.left());
    let right_slot_left = (dur_right - dur_galley.size().x).min(remove_left) - 10.0;
    if let Some(remove) = remove_resp.filter(|_| hovered && !is_active) {
        if remove.hovered() {
            ui.painter().circle_filled(
                remove.rect.center(),
                11.0,
                unorm_tint(palette.on_surface, 0.10 * alpha),
            );
        }
        paint_icon(
            ui.painter(),
            IconKey::Close,
            remove.rect.center(),
            10.5,
            sub_fg,
        );
    } else {
        ui.painter().galley(
            pos2(
                dur_right - dur_galley.size().x,
                row_rect.center().y - dur_galley.size().y * 0.5,
            ),
            dur_galley,
            sub_fg,
        );
    }

    let text_left = thumb_rect.right() + 12.0;
    let text_right = right_slot_left.max(text_left);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 5.0),
        pos2(text_right, row_rect.bottom() - 5.0),
    );
    let mut artist_clicked = false;
    child_no_advance(
        ui,
        UiBuilder::new()
            .id_salt(id)
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(&track.title)
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(title_fg),
                )
                .truncate()
                .selectable(false),
            );
            if artist_link {
                let link_col = if is_active {
                    palette.on_primary_container
                } else {
                    palette.primary
                };
                let art_col = if hovered || is_active {
                    unorm_tint(link_col, alpha)
                } else {
                    sub_fg
                };
                artist_clicked =
                    render_artist_link(ui, &track.artist, art_col, link_col, is_active, alpha)
                        .clicked();
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.artist)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(sub_fg),
                    )
                    .truncate()
                    .selectable(false),
                );
            }
        },
    );
    artist_clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    #[test]
    fn active_row_uses_medium_radius_not_full_pill() {
        let max_non_pill = QUEUE_ROW_H * 0.4;
        assert!(
            f32::from(QUEUE_ACTIVE_ROW_RADIUS) < max_non_pill,
            "active radius {QUEUE_ACTIVE_ROW_RADIUS} must be < {max_non_pill}"
        );
        for idx in 0..3 {
            assert_eq!(
                queue_row_rounding(idx, 3, true),
                CornerRadius::same(QUEUE_ACTIVE_ROW_RADIUS)
            );
        }
        assert_eq!(queue_row_rounding(0, 1, false), CornerRadius::same(16));
        assert_eq!(
            queue_row_rounding(0, 3, false),
            CornerRadius { nw: 16, ne: 16, sw: 4, se: 4 }
        );
        assert_eq!(queue_row_rounding(1, 3, false), CornerRadius::same(4));
        assert_eq!(
            queue_row_rounding(2, 3, false),
            CornerRadius { nw: 4, ne: 4, sw: 16, se: 16 }
        );
    }

    #[test]
    fn inactive_row_fill_is_transparent_and_hover_uses_surface_container_high() {
        for dark in [false, true] {
            let palette = generate_palette(
                DEFAULT_M3E_SEED,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                dark,
            );
            let (rest, _, _) = queue_row_colors(&palette, false, false);
            assert_eq!(rest.a(), 0, "inactive row must be transparent");
            let (hov, _, _) = queue_row_colors(&palette, false, true);
            assert_eq!(hov, palette.surface_container_high);
            let (act, on_act, _) = queue_row_colors(&palette, true, false);
            assert_eq!(act, palette.primary_container);
            assert_eq!(on_act, palette.on_primary_container);
        }
    }

    #[test]
    fn scrollbar_gutter_never_overlaps_row_or_remove_button() {
        let viewport = Rect::from_min_size(pos2(10.0, 20.0), vec2(320.0, 240.0));
        let (row_rect, gutter_rect) = queue_row_and_gutter_rects(viewport, 32.0, QUEUE_ROW_H);
        let remove_rect = queue_row_remove_rect(row_rect);
        assert_eq!(row_rect.right(), gutter_rect.left());
        assert!(gutter_rect.width() >= QUEUE_SCROLLBAR_GUTTER - 0.01);
        assert!(
            remove_rect.right() <= row_rect.right(),
            "remove button {remove_rect:?} must stay strictly inside row {row_rect:?}"
        );
        assert!(
            remove_rect.right() <= gutter_rect.left(),
            "remove button must not collide with scrollbar gutter {gutter_rect:?}"
        );
    }

    #[test]
    fn playback_marker_throttles_or_skips_repaint_when_paused_hidden_or_offscreen() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0));
        let visible_thumb = Rect::from_min_size(pos2(20.0, 20.0), vec2(40.0, 40.0));
        let offscreen_thumb = Rect::from_min_size(pos2(20.0, 900.0), vec2(40.0, 40.0));

        let mut out = egui::FullOutput::default();
        for frame_idx in 0..3 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame_idx as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!paint_queue_playback_marker(ui, visible_thumb, false, true, &palette, 1.0));
                        assert!(!paint_queue_playback_marker(ui, visible_thumb, true, false, &palette, 1.0));
                        assert!(!paint_queue_playback_marker(ui, offscreen_thumb, true, true, &palette, 1.0));
                        assert!(!paint_queue_playback_marker(ui, visible_thumb, true, true, &palette, 0.0));
                        assert!(paint_queue_playback_marker(ui, visible_thumb, true, true, &palette, 1.0));
                    });
                },
            );
        }
        // egui subtracts predicted frame time (~16.7ms) from request_repaint_after(66ms) -> ~49.3ms.
        let delay = out.viewport_output.values().next().unwrap().repaint_delay;
        assert!(
            delay >= Duration::from_millis(45) && delay <= Duration::from_millis(QUEUE_EQ_REPAINT_MS),
            "expected throttled repaint around {QUEUE_EQ_REPAINT_MS}ms (minus predicted dt), got {delay:?}"
        );
    }
}
