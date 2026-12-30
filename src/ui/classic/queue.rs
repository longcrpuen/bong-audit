use std::collections::HashSet;
use std::time::Duration;

use bong::audio::AudioState;
use bong::models::Track;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Mesh, Order, Rect,
    RichText, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::chrome::{titlebar_buttons_rect, titlebar_right_gap};
use crate::ui::classic::icons::{self, HeartAction};
use crate::ui::classic::player_bar::compute_floating_bar_rect;
use crate::ui::classic::preset::{QUEUE_DRAWER_MAX_W, QUEUE_DRAWER_MIN_W};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::widgets::{
    TRACK_ROW_GAP, TRACK_THUMB_PX, apply_download_menu_action, current_bar_color,
    frame_download_status, is_pointer_dragging, is_row_menu_open, paint_artwork_thumb_at,
    paint_current_row_left_bar, paint_download_status_badge, paint_row_thumb_overlay,
    render_auto_vibe_row, render_track_context_menu_button_with_download, row_hover_t,
    row_pill_fill_for_theme_with_look, scaled_row_rect, show_vertical_scroll,
};
use crate::ui::color::{ease_out_cubic, lerp_color, unorm_black, unorm_ink, unorm_tint};
use crate::ui::row_drag::{self, RowDrag, Rows};
use crate::ui::state::{DownloadMenuAction, ViewsActions, WindowActions, format_duration_ms};
use crate::ui::window_frame::handle_drag_response;

const QUEUE_DRAWER_DOCK_MIN_W: f32 = 1000.0;
pub(crate) const QUEUE_DRAWER_ANIM_SECS: f32 = 0.30;
pub(crate) const QUEUE_DISSOLVE_H: f32 = 40.0;

pub(crate) fn queue_uses_bottom_fade(theme: &BongTheme) -> bool {
    // A fully transparent docked bar (Fluent) paints nothing, so there is no slab to dissolve into.
    theme.classic.player_bar_floating
        || (theme.classic.bar_alpha > 0.0 && theme.classic.bar_alpha < 0.99)
}

pub(crate) fn queue_footer_top(screen: Rect, theme: &BongTheme) -> f32 {
    if theme.classic.player_bar_floating {
        compute_floating_bar_rect(screen, &theme.classic).top()
    } else {
        screen.bottom() - theme.bar_height()
    }
}

pub(crate) fn queue_bottom_padding(theme: &BongTheme) -> f32 {
    if theme.classic.player_bar_floating {
        theme.bar_height() + QUEUE_DISSOLVE_H
    } else if queue_uses_bottom_fade(theme) {
        QUEUE_DISSOLVE_H + 16.0
    } else {
        0.0
    }
}

pub(crate) fn queue_effective_cutoff_y(
    screen: Rect,
    panel_rect: Rect,
    theme: &BongTheme,
) -> Option<f32> {
    if !queue_uses_bottom_fade(theme) {
        return None;
    }
    if theme.classic.player_bar_floating {
        let bar = compute_floating_bar_rect(screen, &theme.classic);
        if panel_rect.right() <= bar.left() || panel_rect.left() >= bar.right() {
            return None;
        }
        Some((bar.top() - 6.0).min(panel_rect.bottom()))
    } else {
        Some((queue_footer_top(screen, theme) - 6.0).min(panel_rect.bottom()))
    }
}

pub(crate) fn queue_row_dissolve_alpha(row_top: f32, row_h: f32, cutoff_y: f32) -> f32 {
    let fade_top = cutoff_y - QUEUE_DISSOLVE_H;
    let row_mid = row_top + row_h * 0.5;
    if row_mid <= fade_top {
        1.0
    } else if row_mid >= cutoff_y {
        0.0
    } else {
        let t = ((cutoff_y - row_mid) / QUEUE_DISSOLVE_H).clamp(0.0, 1.0);
        smoothstep(t)
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Dissolves clipped content into the surrounding card color at active scroll edges.
pub(crate) fn paint_scroll_edge_fades(
    painter: &egui::Painter,
    clip_rect: Rect,
    card_bg: Color32,
    fade_h: f32,
    can_scroll_up: bool,
    can_scroll_down: bool,
) {
    paint_scroll_edge_fades_rounded(
        painter,
        clip_rect,
        card_bg,
        fade_h,
        can_scroll_up,
        can_scroll_down,
        egui::CornerRadius::ZERO,
    );
}

/// Same as `paint_scroll_edge_fades`, rounding the bottom seal cap to stay inside rounded drawers/cards.
pub(crate) fn paint_scroll_edge_fades_rounded(
    painter: &egui::Painter,
    clip_rect: Rect,
    card_bg: Color32,
    fade_h: f32,
    can_scroll_up: bool,
    can_scroll_down: bool,
    bottom_rounding: egui::CornerRadius,
) {
    const OUTWARD_SEAL: f32 = 2.0;
    const INWARD_SOLID_CAP: f32 = 4.0;
    const ROUNDED_SEAL_OVERLAP: f32 = 2.0;
    const STOPS: u32 = 6;
    if !clip_rect.is_positive() || card_bg.a() == 0 || fade_h <= 0.0 {
        return;
    }
    let fade_h = fade_h.min(clip_rect.height() * 0.5);
    let cap_h = INWARD_SOLID_CAP.min(fade_h);
    for (active, edge, direction, cap_rounding) in [
        (can_scroll_up, clip_rect.top(), 1.0, egui::CornerRadius::ZERO),
        (
            can_scroll_down,
            clip_rect.bottom(),
            -1.0,
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: bottom_rounding.sw,
                se: bottom_rounding.se,
            },
        ),
    ] {
        if !active {
            continue;
        }
        let rounded = cap_rounding != egui::CornerRadius::ZERO;
        if rounded || cap_h >= fade_h {
            let seal = Rect::from_two_pos(
                pos2(clip_rect.left(), edge - OUTWARD_SEAL * direction),
                pos2(clip_rect.right(), edge + cap_h * direction),
            );
            painter.add(
                egui::epaint::RectShape::filled(seal, cap_rounding, card_bg)
                    .with_round_to_pixels(false),
            );
        }
        if cap_h >= fade_h {
            continue;
        }
        let solid_start = if rounded {
            // egui clamps the corner radii to half the 6px seal height.
            // Starting 4px from the outside edge clears both bottom arcs.
            (cap_h - ROUNDED_SEAL_OVERLAP).max(0.0)
        } else {
            -OUTWARD_SEAL
        };
        let mut mesh = egui::Mesh::default();
        let y = edge + solid_start * direction;
        mesh.colored_vertex(pos2(clip_rect.left(), y), card_bg);
        mesh.colored_vertex(pos2(clip_rect.right(), y), card_bg);
        for stop in 0..STOPS {
            let t = stop as f32 / (STOPS - 1) as f32;
            let y = edge + egui::lerp(cap_h..=fade_h, t) * direction;
            let color = lerp_color(card_bg, Color32::TRANSPARENT, smoothstep(t));
            mesh.colored_vertex(pos2(clip_rect.left(), y), color);
            mesh.colored_vertex(pos2(clip_rect.right(), y), color);
            let i = 2 * stop;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[cfg(test)]
#[test]
fn scroll_edge_fades_paint_only_active_edges_and_seal_fractional_bounds() {
    let ctx = egui::Context::default();
    let viewport = Rect::from_min_max(pos2(30.0, 30.25), pos2(130.0, 130.75));
    let color = Color32::from_rgb(30, 40, 50);
    let fade_h = 24.0;
    for (up, down) in [(false, true), (true, false), (true, true), (false, false)] {
        let parent = viewport.expand(2.0);
        let frame = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(parent);
            paint_scroll_edge_fades(&painter, viewport, color, fade_h, up, down);
        });
        let edges = [(up, viewport.top(), 1.0), (down, viewport.bottom(), -1.0)];
        let active_edges = edges.into_iter().filter(|edge| edge.0);
        assert_eq!(frame.shapes.len(), active_edges.clone().count());
        for (entry, (_, edge, direction)) in frame.shapes.iter().zip(active_edges) {
            assert_eq!(entry.clip_rect, parent);
            let Shape::Mesh(mesh) = &entry.shape else {
                panic!("expected one continuous mesh for each active edge");
            };
            assert_eq!(mesh.vertices.len(), 14);
            assert_eq!(mesh.indices.len(), 36);
            for (quad, indices) in mesh.indices.as_chunks::<6>().0.iter().enumerate() {
                let i = 2 * quad as u32;
                assert_eq!(*indices, [i, i + 1, i + 2, i + 1, i + 3, i + 2]);
            }
            let mut stops = [(-2.0, color); 7];
            for (stop, (distance, fill)) in stops[1..].iter_mut().enumerate() {
                let t = stop as f32 / 5.0;
                *distance = egui::lerp(4.0..=fade_h, t);
                *fill = lerp_color(color, Color32::TRANSPARENT, smoothstep(t));
            }
            for (vertices, (distance, fill)) in mesh.vertices.as_chunks::<2>().0.iter().zip(stops) {
                let y = edge + distance * direction;
                assert_eq!(vertices[0].pos, pos2(viewport.left(), y));
                assert_eq!(vertices[1].pos, pos2(viewport.right(), y));
                assert!(vertices.iter().all(|vertex| vertex.color == fill));
            }
            assert!(
                mesh.vertices[2..]
                    .iter()
                    .step_by(2)
                    .map(|v| v.color.a())
                    .is_sorted_by(|a, b| a > b)
            );
        }
    }
}

#[cfg(test)]
#[test]
fn rounded_bottom_fade_overlaps_the_solid_seal_inside_the_corner_arcs() {
    let ctx = egui::Context::default();
    let viewport = Rect::from_min_max(pos2(30.0, 30.25), pos2(130.0, 130.75));
    let color = Color32::from_rgb(30, 40, 50);
    let corners = egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 6 };
    let frame = ctx.run(egui::RawInput::default(), |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        paint_scroll_edge_fades_rounded(&painter, viewport, color, 6.0, false, true, corners);
    });
    let [seal, fade] = frame.shapes.as_slice() else {
        panic!("expected a rounded seal followed by a fade mesh");
    };
    let (Shape::Rect(seal), Shape::Mesh(mesh)) = (&seal.shape, &fade.shape) else {
        panic!("expected a rounded seal followed by a fade mesh");
    };
    assert_eq!(seal.corner_radius, corners);
    assert_eq!(seal.fill, color);
    assert_eq!(seal.round_to_pixels, Some(false));
    assert_eq!(seal.rect.top(), viewport.bottom() - 4.0);
    assert_eq!(seal.rect.bottom(), viewport.bottom() + 2.0);
    assert_eq!(mesh.vertices.len(), 14);
    assert_eq!(&mesh.indices[..12], &[0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4]);
    let overlap_y = viewport.bottom() - 2.0;
    assert!(overlap_y - seal.rect.top() >= 2.0);
    assert!(overlap_y < seal.rect.bottom() - seal.rect.height() * 0.5);
    assert!(viewport.contains_rect(mesh.calc_bounds()));
    let (solid_rows, _) = mesh.vertices[..4].as_chunks::<2>();
    for (vertices, y) in solid_rows.iter().zip([overlap_y, seal.rect.top()]) {
        assert_eq!(vertices[0].pos, pos2(viewport.left(), y));
        assert_eq!(vertices[1].pos, pos2(viewport.right(), y));
        assert!(vertices.iter().all(|vertex| vertex.color == color));
    }
    for vertex in &mesh.vertices[12..] {
        assert_eq!(vertex.pos.y, viewport.bottom() - 6.0);
        assert_eq!(vertex.color, Color32::TRANSPARENT);
    }
}

#[cfg(test)]
#[test]
fn rounded_bottom_seal_retains_corner_radii_when_the_fade_is_short() {
    let ctx = egui::Context::default();
    let viewport = Rect::from_min_size(pos2(30.0, 30.25), vec2(120.0, 100.0));
    let color = Color32::from_rgb(30, 40, 50);
    let corners = egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 6 };
    let frame = ctx.run(egui::RawInput::default(), |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        paint_scroll_edge_fades_rounded(&painter, viewport, color, 1.0, false, true, corners);
    });
    assert_eq!(frame.shapes.len(), 1);
    assert!(matches!(
        &frame.shapes[0].shape,
        Shape::Rect(cap) if cap.corner_radius == corners && cap.fill == color
            && cap.rect.top() == viewport.bottom() - 1.0
            && cap.rect.bottom() == viewport.bottom() + 2.0
    ));
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct QueueHeaderLayout {
    pub header_rect: Rect,
    pub title_rect: Rect,
    pub trash_rect: Rect,
    pub close_rect: Rect,
    pub auto_vibe_rect: Rect,
}

pub(crate) fn compute_queue_header_layout(
    screen: Rect,
    panel_rect: Rect,
    side_pad: f32,
    classic_titlebar: bool,
) -> QueueHeaderLayout {
    let btn_rect = titlebar_buttons_rect(screen, classic_titlebar);
    let right_gap = titlebar_right_gap(screen, classic_titlebar);
    let header_top = panel_rect.top() + 14.0;
    let header_h = 34.0_f32;
    let header_left = panel_rect.left() + side_pad;
    let controls_limit = screen.right() - right_gap;
    let header_right = if panel_rect.top() < btn_rect.bottom() && panel_rect.right() > controls_limit {
        controls_limit.min(panel_rect.right() - side_pad)
    } else {
        panel_rect.right() - side_pad
    }
    .max(header_left + 94.0);

    let btn_sz = 32.0_f32;
    let btn_gap = 6.0_f32;
    let title_gap = 8.0_f32;
    let btn_top = header_top + (header_h - btn_sz) * 0.5;

    let close_rect = Rect::from_min_size(pos2(header_right - btn_sz, btn_top), vec2(btn_sz, btn_sz));
    let trash_rect = Rect::from_min_size(
        pos2(close_rect.left() - btn_gap - btn_sz, btn_top),
        vec2(btn_sz, btn_sz),
    );
    let title_right = (trash_rect.left() - title_gap).max(header_left + 16.0);
    let title_rect = Rect::from_min_max(
        pos2(header_left, header_top),
        pos2(title_right, header_top + header_h),
    );
    let header_rect = Rect::from_min_max(
        pos2(header_left, header_top),
        pos2(header_right, header_top + header_h),
    );

    let auto_vibe_top = (header_top + header_h).max(btn_rect.bottom()) + 8.0;
    let auto_vibe_rect = Rect::from_min_size(
        pos2(header_left, auto_vibe_top),
        vec2((panel_rect.width() - side_pad * 2.0).max(40.0), 28.0),
    );

    QueueHeaderLayout {
        header_rect,
        title_rect,
        trash_rect,
        close_rect,
        auto_vibe_rect,
    }
}

pub(crate) fn apply_queue_row_click(
    idx: usize,
    current: Option<usize>,
    actions: &mut ViewsActions,
) {
    if current == Some(idx) {
        actions.toggle_pause = true;
    } else {
        actions.play_queue_index = Some(idx);
    }
}

pub(crate) fn should_autoscroll_queue(
    ctx: &egui::Context,
    salt: &str,
    state: &AudioState,
) -> bool {
    let cur_id = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref())
        .map(|t| t.id);
    let cur_key = (state.queue_index, cur_id);
    let mem_id = Id::new(("queue_autoscroll", salt));
    let prev_key = ctx.data(|d| d.get_temp::<(Option<usize>, Option<u64>)>(mem_id));
    if prev_key != Some(cur_key) {
        ctx.data_mut(|d| d.insert_temp(mem_id, cur_key));
        true
    } else {
        false
    }
}

pub fn clamp_queue_drawer_width(width: f32, screen_w: f32) -> f32 {
    let max_fit = (screen_w - 24.0).max(QUEUE_DRAWER_MIN_W);
    width
        .clamp(QUEUE_DRAWER_MIN_W, QUEUE_DRAWER_MAX_W)
        .min(max_fit)
}

pub fn queue_drawer_ease(raw_t: f32, opening: bool) -> f32 {
    let t = raw_t.clamp(0.0, 1.0);
    if opening {
        ease_out_cubic(t)
    } else {
        1.0 - ease_out_cubic(1.0 - t)
    }
}

pub fn queue_drawer_surface(theme: &BongTheme, is_floating: bool) -> (Color32, Stroke) {
    // Docked Outer Queue (>= 1000px) is completely frameless with zero box fill or divider.
    if !is_floating {
        return (Color32::TRANSPARENT, Stroke::NONE);
    }
    if theme.is_light {
        (unorm_tint(Color32::WHITE, 0.94), Stroke::NONE)
    } else {
        let base = theme.surface_elevated();
        let fill = if theme.glass_on {
            unorm_tint(base, 0.90)
        } else {
            base
        };
        (fill, Stroke::NONE)
    }
}

fn paint_queue_left_edge(ctx: &egui::Context, theme: &BongTheme, rect: Rect) {
    paint_queue_left_shadow(ctx, theme, rect);
}

fn paint_queue_left_shadow(ctx: &egui::Context, theme: &BongTheme, rect: Rect) {
    const W: f32 = 28.0;
    let peak = if theme.is_light { 0.10 } else { 0.38 };
    let stops = [(0.0_f32, 0.0_f32), (0.45, 0.16), (0.78, 0.50), (1.0, 1.0)];
    let mut mesh = Mesh::default();
    for (t, k) in stops {
        let x = rect.left() - W + W * t;
        let c = unorm_black(peak * k);
        mesh.colored_vertex(pos2(x, rect.top()), c);
        mesh.colored_vertex(pos2(x, rect.bottom()), c);
    }
    for i in 0..(stops.len() as u32 - 1) {
        let b = i * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        Id::new("bong_queue_left_shadow"),
    ))
    .add(Shape::mesh(mesh));
}

pub(crate) fn handle_queue_left_edge_resize(
    ctx: &egui::Context,
    theme: &BongTheme,
    panel_rect: Rect,
    drawer_width: &mut f32,
    screen_w: f32,
) -> bool {
    let mut width_changed = false;
    let handle_rect = Rect::from_min_max(
        pos2(panel_rect.left() - 4.0, panel_rect.top()),
        pos2(panel_rect.left() + 4.0, panel_rect.bottom()),
    );
    egui::Area::new(Id::new("bong_queue_drawer_resize_handle"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .fixed_pos(handle_rect.min)
        .default_size(handle_rect.size())
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(handle_rect.size(), Sense::drag());
            let hovered = resp.hovered() || resp.dragged();
            if hovered {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                let line_x = panel_rect.left() + 1.0;
                ui.painter().line_segment(
                    [pos2(line_x, panel_rect.top()), pos2(line_x, panel_rect.bottom())],
                    Stroke::new(2.0_f32, unorm_ink(theme.is_light, 0.22)),
                );
            }
            if resp.dragged() {
                let dx = resp.drag_delta().x;
                if dx.abs() > 0.01 {
                    let next = clamp_queue_drawer_width(*drawer_width - dx, screen_w);
                    if (next - *drawer_width).abs() > 0.1 {
                        *drawer_width = next;
                        ctx.request_repaint();
                    }
                }
            }
            if resp.drag_stopped() {
                width_changed = true;
            }
        });
    width_changed
}

/// Renders the drag-resizable `0.30s` ease-out animated right Side Queue Drawer (`260..=520px`).
/// Returns `(actions, close_requested, is_animating, width_changed)`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_queue_drawer(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    open: bool,
    player_bar_h: f32,
    drawer_width: &mut f32,
    win_actions: &mut WindowActions,
) -> (ViewsActions, bool, bool, bool) {
    render_queue_drawer_with_drag(
        ctx,
        theme,
        state,
        liked_ids,
        artwork,
        open,
        player_bar_h,
        drawer_width,
        win_actions,
        None,
    )
}

/// Renders the drag-resizable `0.30s` ease-out animated right Side Queue Drawer (`260..=520px`)
/// with optional cross-list / reorder `RowDrag` support.
#[allow(clippy::too_many_arguments)]
pub fn render_queue_drawer_with_drag(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    open: bool,
    player_bar_h: f32,
    drawer_width: &mut f32,
    win_actions: &mut WindowActions,
    mut row_drag: Option<&mut Option<RowDrag>>,
) -> (ViewsActions, bool, bool, bool) {
    let raw_q = ctx
        .animate_bool_with_time(
            Id::new("queue-drawer"),
            open,
            theme.scaled_anim_secs(QUEUE_DRAWER_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let q = queue_drawer_ease(raw_q, open).clamp(0.0, 1.0);
    let is_animating = raw_q > 0.0 && raw_q < 1.0;
    if is_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    if q <= 0.01 {
        return (ViewsActions::default(), false, is_animating, false);
    }

    let mut actions = ViewsActions::default();
    let mut close_requested = false;
    let mut width_changed = false;
    let screen = ctx.screen_rect();
    let drawer_w = clamp_queue_drawer_width(*drawer_width, screen.width());
    let docked = screen.width() >= QUEUE_DRAWER_DOCK_MIN_W;

    if docked {
        let (docked_fill, _) = queue_drawer_surface(theme, false);
        let mut side_rect = Rect::NOTHING;
        egui::SidePanel::right("queue_drawer")
            .resizable(false)
            .exact_width((drawer_w * q).max(1.0))
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(docked_fill)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                let clip_rect = ui.max_rect();
                side_rect = clip_rect;
                ui.set_clip_rect(clip_rect);
                let full_rect =
                    Rect::from_min_size(clip_rect.min, vec2(drawer_w, clip_rect.height()));
                render_queue_drawer_contents(
                    ui,
                    theme,
                    state,
                    liked_ids,
                    artwork,
                    screen,
                    full_rect,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                    row_drag.as_deref_mut(),
                );
            });
        if open && !is_animating && side_rect != Rect::NOTHING {
            width_changed =
                handle_queue_left_edge_resize(ctx, theme, side_rect, drawer_width, screen.width());
        }
    } else {
        let top = screen.top();
        let bottom = (screen.bottom() - player_bar_h).max(top + 80.0);
        let drawer_h = bottom - top;
        let x = screen.right() - drawer_w * q;
        let drawer_rect = Rect::from_min_size(pos2(x, top), vec2(drawer_w, drawer_h));
        let visible_clip =
            Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));

        if open && drawer_rect.left() > screen.left() + 1.0 {
            let outside_rect =
                Rect::from_min_max(pos2(screen.left(), top), pos2(drawer_rect.left(), bottom));
            egui::Area::new(Id::new("bong_queue_drawer_backdrop"))
                .order(Order::Foreground)
                .movable(false)
                .default_size(outside_rect.size())
                .fixed_pos(outside_rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    let (_, resp) = ui.allocate_exact_size(outside_rect.size(), Sense::click());
                    if resp.clicked() {
                        close_requested = true;
                    }
                });
        }

        let (floating_fill, _) = queue_drawer_surface(theme, true);
        let mut float_panel_rect = drawer_rect;
        egui::Area::new(Id::new("bong_queue_drawer_overlay"))
            .order(Order::Foreground)
            .movable(false)
            .default_size(vec2(drawer_w, drawer_h))
            .fixed_pos(drawer_rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(visible_clip);
                let (panel_rect, _) =
                    ui.allocate_exact_size(vec2(drawer_w, drawer_h), Sense::click());
                float_panel_rect = panel_rect;
                ui.painter()
                    .rect_filled(panel_rect, CornerRadius::ZERO, floating_fill);
                paint_queue_left_edge(ctx, theme, panel_rect);
                render_queue_drawer_contents(
                    ui,
                    theme,
                    state,
                    liked_ids,
                    artwork,
                    screen,
                    panel_rect,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                    row_drag,
                );
            });
        if open && !is_animating {
            width_changed = handle_queue_left_edge_resize(
                ctx,
                theme,
                float_panel_rect,
                drawer_width,
                screen.width(),
            );
        }
    }

    if theme.classic.player_bar_floating {
        ctx.move_to_top(egui::LayerId::new(
            Order::Foreground,
            Id::new("bong_player_bar_layer"),
        ));
    }

    (actions, close_requested, is_animating, width_changed)
}

#[allow(clippy::too_many_arguments)]
fn render_queue_drawer_contents(
    ui: &mut Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    screen: Rect,
    panel_rect: Rect,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
    win_actions: &mut WindowActions,
    row_drag: Option<&mut Option<RowDrag>>,
) {
    let side_pad = theme.classic.queue_look.side_pad;
    let hdr = compute_queue_header_layout(screen, panel_rect, side_pad, theme.classic_titlebar);

    let drag_right = (hdr.trash_rect.left() - 2.0).min(hdr.header_rect.right());
    if drag_right > panel_rect.left() + 8.0 {
        let drag_rect = Rect::from_min_max(
            panel_rect.min,
            pos2(drag_right, (hdr.header_rect.bottom() + 2.0).min(panel_rect.bottom())),
        );
        let drag_resp = ui.interact(
            drag_rect,
            ui.make_persistent_id("bong_queue_drawer_top_drag"),
            Sense::click_and_drag(),
        );
        handle_drag_response(&drag_resp, win_actions);
    }

    let pill_hover = unorm_ink(theme.is_light, 0.12);

    let max_title_w = hdr.title_rect.width().max(16.0);
    let mut title_job = egui::text::LayoutJob::simple_singleline(
        theme.tr("Hàng đợi", "Queue").to_owned(),
        theme.display(20.0),
        theme.on_surface,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: max_title_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    let title_pos = pos2(
        hdr.title_rect.left(),
        hdr.title_rect.center().y - title_galley.size().y * 0.5,
    );
    ui.painter().galley(title_pos, title_galley, theme.on_surface);

    let queue_empty = state.queue.is_empty();
    let trash_resp = ui.interact(
        hdr.trash_rect,
        ui.make_persistent_id("bong_queue_clear_btn"),
        if queue_empty { Sense::hover() } else { Sense::click() },
    );
    let trash_hov = !queue_empty && trash_resp.hovered();
    if trash_hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .circle_filled(hdr.trash_rect.center(), 16.0, pill_hover);
    }
    let trash_fg = if queue_empty {
        theme.text_faint.gamma_multiply(0.45)
    } else if trash_hov {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    icons::paint_trash_icon(ui.painter(), hdr.trash_rect.center(), 19.5, trash_fg);
    if !queue_empty
        && trash_resp
            .on_hover_text(theme.tr("Xóa hàng đợi", "Clear queue"))
            .clicked()
    {
        actions.clear_queue = true;
    }

    let close_resp = ui.interact(
        hdr.close_rect,
        ui.make_persistent_id("bong_queue_close_btn"),
        Sense::click(),
    );
    let close_hov = close_resp.hovered();
    if close_hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .circle_filled(hdr.close_rect.center(), 16.0, pill_hover);
    }
    let close_fg = if close_hov {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    icons::paint_close_icon(ui.painter(), hdr.close_rect.center(), 20.0, close_fg);
    if close_resp
        .on_hover_text(theme.tr("Đóng hàng đợi", "Close queue"))
        .clicked()
    {
        *close_requested = true;
    }

    if render_auto_vibe_row(
        ui,
        "bong_queue_auto_vibe_row",
        Some(hdr.auto_vibe_rect),
        state.auto_radio_enabled,
        None,
        theme,
    ) {
        actions.set_auto_radio_enabled = Some(!state.auto_radio_enabled);
    }

    let cutoff_y = queue_effective_cutoff_y(screen, panel_rect, theme);
    let body_top = (hdr.auto_vibe_rect.bottom() + 8.0).min(panel_rect.bottom());
    let body_bottom = cutoff_y.unwrap_or(panel_rect.bottom()).max(body_top);
    let body_rect = Rect::from_min_max(
        pos2(panel_rect.left(), body_top),
        pos2(
            panel_rect.right().max(panel_rect.left() + side_pad * 2.0 + 40.0),
            body_bottom,
        ),
    );
    let pad_i8 = side_pad.round().clamp(0.0, 127.0) as i8;

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(body_rect));
            let list_id = Id::new("bong_queue_drawer_list");
            let row_h = theme.classic.row_look.height;
            if state.queue.is_empty() {
                Frame::NONE
                    .inner_margin(Margin::symmetric(pad_i8, 0))
                    .show(ui, |ui| {
                        Frame::new()
                            .fill(unorm_ink(theme.is_light, 0.04))
                            .corner_radius(CornerRadius::same(theme.classic.queue_look.radius))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(theme.tr(
                                            "Hàng đợi đang trống.",
                                            "Queue is empty.",
                                        ))
                                        .font(theme.ui_font(13.0))
                                        .color(theme.on_surface),
                                    );
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(theme.tr(
                                            "Nhấn vào bài hát để phát hoặc nhấn + để thêm.",
                                            "Click a track to play or add tracks to your queue.",
                                        ))
                                        .font(theme.body_font(12.0))
                                        .color(theme.on_surface_variant),
                                    );
                                });
                            });
                    });
                if let Some(drag) = row_drag {
                    let rows = Rows {
                        top: body_rect.top() + 8.0,
                        first: 0,
                        lowest: 0,
                        end: 0,
                        row_stride: row_h + TRACK_ROW_GAP,
                        item_spacing_y: TRACK_ROW_GAP,
                        accent: theme.primary,
                        spaced: None,
                    };
                    if let Some((gap, track)) = row_drag::receive(ui, drag, list_id, rows) {
                        actions.insert_queue_at = Some((gap, track));
                    }
                }
            } else {
                let autoscroll =
                    should_autoscroll_queue(ui.ctx(), "global_queue_scroll", state);
                let mut row_drag = row_drag;
                let scroll_out = show_vertical_scroll(ui, "global_queue_scroll", false, |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(body_rect));
                            Frame::NONE
                                .inner_margin(Margin::symmetric(pad_i8, 0))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                                    let row_w = ui.available_width();
                                    let list_top = ui.cursor().min.y;
                                    for (idx, track) in state.queue.iter().enumerate() {
                                        let is_cur = state.queue_index == Some(idx);
                                        let row_top = ui.cursor().min.y;
                                        let row_alpha = cutoff_y.map_or(1.0, |cy| {
                                            queue_row_dissolve_alpha(row_top, row_h, cy)
                                        });
                                        let row_rect =
                                            Rect::from_min_size(ui.cursor().min, vec2(row_w, row_h));
                                        if row_alpha <= 0.004 || !ui.is_rect_visible(row_rect) {
                                            let (skipped_rect, _) = ui
                                                .allocate_exact_size(vec2(row_w, row_h), Sense::empty());
                                            if autoscroll && is_cur {
                                                ui.scroll_to_rect(skipped_rect, Some(Align::Center));
                                            }
                                            continue;
                                        }
                                        ui.scope(|ui| {
                                            if row_alpha < 0.999 {
                                                ui.multiply_opacity(row_alpha);
                                            }
                                            if let Some(drag) = row_drag.as_deref_mut() {
                                                row_drag::grip(ui, drag, list_id, idx, track, row_h);
                                            }
                                            let row_outcome = render_queue_track_row(
                                                ui,
                                                theme,
                                                artwork,
                                                ("queue_drawer_row", idx, track.id),
                                                track,
                                                row_w,
                                                is_cur,
                                                state.is_playing,
                                                liked_ids.contains(&track.id),
                                                true,
                                            );
                                            if autoscroll && is_cur {
                                                ui.scroll_to_rect(row_outcome.rect, Some(Align::Center));
                                            }
                                            apply_queue_row_outcome(
                                                row_outcome,
                                                track,
                                                idx,
                                                state.queue_index,
                                                actions,
                                            );
                                        });
                                    }
                                    if let Some(drag) = row_drag {
                                        let rows = Rows {
                                            top: list_top,
                                            first: 0,
                                            lowest: 0,
                                            end: state.queue.len(),
                                            row_stride: row_h + TRACK_ROW_GAP,
                                            item_spacing_y: TRACK_ROW_GAP,
                                            accent: theme.primary,
                                            spaced: None,
                                        };
                                        if let Some(dropped) =
                                            row_drag::feedback(ui, drag, list_id, rows, theme, artwork)
                                        {
                                            actions.reorder_queue =
                                                Some((dropped.from, dropped.gap, dropped.track_id));
                                        }
                                        if let Some((gap, track)) =
                                            row_drag::receive(ui, drag, list_id, rows)
                                        {
                                            actions.insert_queue_at = Some((gap, track));
                                        }
                                    }
                                    let bottom_pad = if cutoff_y.is_some() {
                                        queue_bottom_padding(theme)
                                    } else {
                                        0.0
                                    };
                                    if bottom_pad > 0.0 {
                                        ui.add_space(bottom_pad);
                                    }
                                });
                });
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::new("bong_queue_drawer_scroll_y"), scroll_out.state.offset.y);
                    d.insert_temp(Id::new("bong_queue_drawer_scroll_id"), scroll_out.id);
                });
            }
        },
    );
}

pub(crate) fn apply_queue_row_outcome(
    outcome: QueueRowOutcome,
    track: &Track,
    idx: usize,
    current: Option<usize>,
    actions: &mut ViewsActions,
) {
    if outcome.artist_clicked {
        actions.open_artist_by_name = Some((track.artist.clone(), track.permalink_url.clone()));
    }
    if outcome.like_clicked {
        actions.toggle_like = Some(track.clone());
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
    apply_download_menu_action(outcome.download_action, track, actions);
    if outcome.remove_clicked {
        actions.remove_queue_index = Some(idx);
    } else if outcome.row_clicked {
        apply_queue_row_click(idx, current, actions);
    }
}

pub(crate) fn child_no_advance(ui: &mut Ui, builder: UiBuilder, f: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(builder);
    f(&mut child);
}

pub(crate) struct QueueRowOutcome {
    pub row_clicked: bool,
    pub artist_clicked: bool,
    pub remove_clicked: bool,
    pub like_clicked: bool,
    pub play_next_clicked: bool,
    pub enqueue_clicked: bool,
    pub copy_url_clicked: bool,
    pub download_action: Option<DownloadMenuAction>,
    pub rect: Rect,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_queue_track_row(
    ui: &mut Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl std::hash::Hash,
    track: &Track,
    row_w: f32,
    is_current: bool,
    is_playing: bool,
    is_liked: bool,
    allow_remove: bool,
) -> QueueRowOutcome {
    let row_id = ui.make_persistent_id(id_salt);
    let menu_id = row_id.with("menu");
    let heart_id = row_id.with("heart");
    let look = theme.classic.row_look;
    let q_look = theme.classic.queue_look;
    let (row_rect, row_resp) =
        ui.allocate_exact_size(vec2(row_w, look.height), Sense::click());
    if !ui.is_rect_visible(row_rect) {
        return QueueRowOutcome {
            row_clicked: false,
            artist_clicked: false,
            remove_clicked: false,
            like_clicked: false,
            play_next_clicked: false,
            enqueue_clicked: false,
            copy_url_clicked: false,
            download_action: None,
            rect: row_rect,
        };
    }
    let menu_open = is_row_menu_open(ui.ctx(), menu_id);
    let pointer_in = (!is_pointer_dragging(ui) && ui.rect_contains_pointer(row_rect)) || menu_open;
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = row_hover_t(
        ui,
        row_id.with("hov"),
        pointer_in,
        theme.scaled_anim_secs(0.10),
    );
    let rounding = CornerRadius::same(q_look.radius.min(look.radius));
    let pill_rect = scaled_row_rect(row_rect, look.hover_scale, hover_t);
    if let Some(fill) = row_pill_fill_for_theme_with_look(theme, look, is_current, hover_t) {
        ui.painter().rect_filled(pill_rect, rounding, fill);
    }
    if is_current && look.current_bar_px > 0.0 {
        paint_current_row_left_bar(
            ui.painter(),
            pill_rect,
            look.current_bar_px,
            current_bar_color(theme),
            ui.opacity(),
        );
    }

    let cy = pill_rect.center().y;
    let pad_x = 12.0_f32;
    let thumb_rounding = CornerRadius::same(q_look.thumb_radius);
    let thumb_grow = if look.hover_scale > 1.001 {
        TRACK_THUMB_PX * (look.hover_scale - 1.0) * 0.6 * hover_t
    } else {
        0.0
    };
    let art_slot = Rect::from_min_size(
        pos2(pill_rect.left() + pad_x, cy - TRACK_THUMB_PX * 0.5),
        vec2(TRACK_THUMB_PX, TRACK_THUMB_PX),
    );
    let art_rect = art_slot.expand(thumb_grow);
    paint_artwork_thumb_at(
        ui,
        artwork,
        track.artwork_url.as_deref(),
        track.title.chars().next(),
        art_rect,
        thumb_rounding,
        theme,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    );
    paint_row_thumb_overlay(
        ui,
        row_id.with("eq"),
        art_rect,
        thumb_rounding,
        is_current,
        is_playing,
        pointer_in,
        theme.classic.row_look.image_dim,
    );

    let slot_w = if pointer_in {
        if allow_remove { 96.0 } else { 66.0 }
    } else {
        48.0
    };
    let slot_rect = Rect::from_min_max(
        pos2(
            (pill_rect.right() - pad_x - slot_w).max(art_rect.right() + 14.0),
            cy - 15.0,
        ),
        pos2(pill_rect.right() - pad_x, cy + 15.0),
    );
    let text_x = art_rect.right() + 14.0;
    let text_w = (slot_rect.left() - text_x - 8.0).max(48.0);

    let title_color = if is_current {
        let cover_acc = track
            .artwork_url
            .as_deref()
            .and_then(|u| artwork.accent_color(u));
        theme.active_row_title_color(cover_acc)
    } else {
        theme.on_surface
    };

    let title_font = if is_current {
        theme.bold(14.5)
    } else {
        theme.semibold(14.5)
    };
    let mut title_job = egui::text::LayoutJob::simple_singleline(
        track.title.clone(),
        title_font,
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

    let mut artist_clicked = false;
    let mut remove_clicked = false;
    let mut like_clicked = false;
    let mut play_next_clicked = false;
    let mut enqueue_clicked = false;
    let mut copy_url_clicked = false;
    let mut download_action = None;
    let download_status = frame_download_status(ui.ctx(), track.id);
    let mut secondary_interacted = false;

    if !track.artist.trim().is_empty() {
        let mut artist_job = egui::text::LayoutJob::simple_singleline(
            track.artist.clone(),
            theme.body_font(13.0),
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
        let artist_resp = ui.interact(artist_rect, row_id.with("artist"), Sense::click());
        let artist_hovered = !is_pointer_dragging(ui) && ui.rect_contains_pointer(artist_rect);
        if artist_hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let artist_color = if artist_hovered {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        ui.painter()
            .galley(pos2(text_x, cy + 2.0), artist_galley, artist_color);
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
    }
    child_no_advance(
        ui,
        UiBuilder::new()
            .max_rect(slot_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            if pointer_in {
                ui.spacing_mut().item_spacing.x = 3.0;
                let (pn, enq, copy, _, menu_interacted, dl_act) =
                    render_track_context_menu_button_with_download(
                        ui,
                        theme,
                        menu_id,
                        true,
                        vec2(28.0, 28.0),
                        17.0,
                        download_status,
                    );
                play_next_clicked = pn;
                enqueue_clicked = enq;
                copy_url_clicked = copy;
                download_action = dl_act;
                if menu_interacted {
                    secondary_interacted = true;
                }

                if allow_remove {
                    let rm_resp = icons::icon_only_button(
                        ui,
                        vec2(28.0, 28.0),
                        CornerRadius::same(14),
                        Color32::TRANSPARENT,
                        theme.error_container,
                        Some(theme.tr("Xóa khỏi hàng đợi", "Remove from queue")),
                        |p, c, hovered| {
                            let fg = if hovered {
                                theme.error
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_trash_icon(p, c, 16.5, fg);
                        },
                    );
                    if rm_resp.clicked() {
                        remove_clicked = true;
                        secondary_interacted = true;
                    } else if rm_resp.hovered() || rm_resp.is_pointer_button_down_on() {
                        secondary_interacted = true;
                    }
                }

                let (heart_act, heart_resp) = icons::borderless_heart_button(
                    ui,
                    heart_id,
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
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(format_duration_ms(track.duration_ms))
                            .font(theme.regular(12.0))
                            .color(theme.text_faint),
                    )
                    .selectable(false),
                );
                paint_download_status_badge(ui, download_status, theme);
            }
        },
    );

    QueueRowOutcome {
        row_clicked: !secondary_interacted && row_resp.clicked(),
        artist_clicked,
        remove_clicked,
        like_clicked,
        play_next_clicked,
        enqueue_clicked,
        copy_url_clicked,
        download_action,
        rect: row_rect,
    }
}

#[cfg(test)]
mod tests {
    use bong::models::{CrossfadeStyle, RepeatMode};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
    use crate::ui::color::{blend_over, wcag_contrast};
    use crate::ui::fonts::configure_vietnamese_fonts;

    fn sample_state(tracks: Vec<Track>) -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: tracks.first().cloned(),
            loading_track: None,
            queue: tracks.into(),
            queue_index: Some(0),
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        }
    }

    #[test]
    fn queue_drawer_clamps_width_and_uses_light_dark_unorm_row_fills() {
        assert_eq!(clamp_queue_drawer_width(100.0, 1280.0), 260.0);
        assert_eq!(clamp_queue_drawer_width(700.0, 1280.0), 520.0);
        assert_eq!(clamp_queue_drawer_width(410.0, 1280.0), 410.0);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = vec![Track {
            id: 7,
            title: "Light Queue Track".into(),
            artist: "Artist".into(),
            duration_ms: 215_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/7".into(),
            transcodings: Vec::new(),
        }];
        let state = sample_state(tracks);

        let cfg = AppearanceConfig {
            preset: PresetId::Fluent,
            theme_mode: ThemeMode::Light,
            ..Default::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, true);
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut width = 340.0;
        let mut win_actions = WindowActions::default();
        let liked = HashSet::new();

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 720.0))),
                ..Default::default()
            },
            |ctx| {
                let _ = render_queue_drawer(
                    ctx,
                    &theme,
                    &state,
                    &liked,
                    &mut artwork,
                    true,
                    72.0,
                    &mut width,
                    &mut win_actions,
                );
            },
        );
        let row_fill = out.shapes.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Rect(r)
                if r.corner_radius
                    == CornerRadius::same(
                        theme.classic.queue_look.radius.min(theme.classic.row_look.radius),
                    )
                    && r.rect.height() >= 54.0 =>
            {
                Some(r.fill)
            }
            _ => None,
        });
        let expected_fill = crate::ui::color::unorm_black(theme.classic.row_look.current_alpha);
        assert_eq!(row_fill, Some(expected_fill));
        assert_eq!(queue_drawer_surface(&theme, false), (Color32::TRANSPARENT, Stroke::NONE));
        let row_bg = blend_over(expected_fill, theme.surface);
        assert!(wcag_contrast(theme.text_faint, row_bg) >= 3.0);
        assert!(wcag_contrast(theme.on_surface, row_bg) >= 4.5);
        let dur_is_regular = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) if t.galley.job.text == "03:35" => t
                .galley
                .job
                .sections
                .iter()
                .all(|s| s.format.font_id == theme.regular(12.0)),
            _ => false,
        });
        assert!(dur_is_regular, "queue row duration must use theme.regular(12.0)");
    }

    fn six_tracks() -> Vec<Track> {
        (0..6_u64)
            .map(|i| Track {
                id: 100 + i,
                title: format!("Queue Track {i}"),
                artist: format!("Artist {i}"),
                duration_ms: 180_000 + i * 1000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/{i}"),
                transcodings: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn queue_jump_preserves_full_history_toggles_active_row_and_renders_preset_indicators() {
        let mut actions = ViewsActions::default();
        apply_queue_row_click(3, Some(1), &mut actions);
        assert_eq!(actions.play_queue_index, Some(3));
        assert!(!actions.toggle_pause);

        let mut same_actions = ViewsActions::default();
        apply_queue_row_click(3, Some(3), &mut same_actions);
        assert_eq!(same_actions.play_queue_index, None);
        assert!(same_actions.toggle_pause);

        let mut jump_back = ViewsActions::default();
        apply_queue_row_click(0, Some(3), &mut jump_back);
        assert_eq!(jump_back.play_queue_index, Some(0));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = six_tracks();
        let mut state = sample_state(tracks.clone());
        state.queue_index = Some(3);
        state.active_track = Some(tracks[3].clone());

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        assert!(should_autoscroll_queue(&ctx, "test_q", &state));
        assert!(!should_autoscroll_queue(&ctx, "test_q", &state));
        state.queue_index = Some(0);
        assert!(should_autoscroll_queue(&ctx, "test_q", &state));
        state.queue_index = Some(3);

        for preset in [PresetId::BetterYtm, PresetId::AppleMusicRefine] {
            let cfg = AppearanceConfig {
                preset,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
            let mut width = 340.0;
            let mut win_actions = WindowActions::default();
            let liked = HashSet::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 900.0))),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        theme.bar_height(),
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            for i in 0..6 {
                let needle = format!("Queue Track {i}");
                assert!(
                    out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Text(t) => t.galley.job.text.contains(&needle),
                        _ => false,
                    }),
                    "{preset:?} must keep all queue history rows visible including {needle}"
                );
            }
            if preset == PresetId::BetterYtm {
                assert!(
                    out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Rect(r) => {
                            (r.rect.width() - 4.0).abs() < 0.1
                                && (r.rect.height() - 64.0).abs() < 0.5
                                && r.fill == Color32::WHITE
                        }
                        _ => false,
                    }),
                    "Better-YTM active queue row must draw full-height 4px white left bar"
                );
            }
        }
    }

    #[test]
    fn floating_queue_drawer_clips_at_cutoff_and_guards_x_intersection() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = sample_state(six_tracks());
        let wide_screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 720.0));
        let narrow_screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        // Wide window: Apple Music Refine 1200px centered bar [360..1560] does NOT overlap right drawer [1580..1920]
        let amr = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let right_drawer = Rect::from_min_size(pos2(1920.0 - 340.0, 0.0), vec2(340.0, 720.0));
        assert_eq!(queue_effective_cutoff_y(wide_screen, right_drawer, &amr), None);

        // Narrow window: 1200px bar overlaps right drawer [940..1280], cutoff_y = footer_top - 6.0
        for preset in [
            PresetId::AppleMusicRefine,
            PresetId::BetterYtm,
            PresetId::Clarity,
            PresetId::Spicy,
        ] {
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            let expected_pad = if theme.classic.player_bar_floating {
                theme.bar_height() + QUEUE_DISSOLVE_H
            } else {
                QUEUE_DISSOLVE_H + 16.0
            };
            assert!(
                (queue_bottom_padding(&theme) - expected_pad).abs() < 0.01,
                "{preset:?} must add footer + dissolve scroll padding"
            );
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut width = 340.0;
            let mut win_actions = WindowActions::default();
            let liked = HashSet::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(narrow_screen),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            let footer_top = queue_footer_top(narrow_screen, &theme);
            let cutoff_y = footer_top - 6.0;
            // No opaque fade slab mesh emitted.
            assert!(
                !out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Mesh(m) => m.vertices.len() >= 20,
                    _ => false,
                }),
                "{preset:?} must not emit legacy opaque fade mesh"
            );
            assert!(
                out.shapes.iter().all(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text.contains("Queue Track") => {
                        cs.clip_rect.bottom() <= cutoff_y + 0.5 && t.pos.y <= cutoff_y + 1.0
                    }
                    _ => true,
                }),
                "{preset:?} queue text must clip at cutoff_y {cutoff_y}"
            );
            // Dissolve curve bounds check:
            assert_eq!(queue_row_dissolve_alpha(cutoff_y - 100.0, 56.0, cutoff_y), 1.0);
            assert_eq!(queue_row_dissolve_alpha(cutoff_y, 56.0, cutoff_y), 0.0);
            let mid = queue_row_dissolve_alpha(cutoff_y - 48.0, 56.0, cutoff_y);
            assert!(mid > 0.0 && mid < 1.0);
        }

        let docked = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Fluent,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(queue_bottom_padding(&docked), 0.0);
        assert_eq!(
            queue_effective_cutoff_y(
                narrow_screen,
                Rect::from_min_size(pos2(940.0, 0.0), vec2(340.0, 640.0)),
                &docked
            ),
            None
        );

        assert!(queue_drawer_ease(0.25, true) > 0.25);
        assert!(queue_drawer_ease(0.75, false) < 0.75);
    }

    #[test]
    fn queue_header_has_20px_bold_heading_14px_top_room_zero_icon_autovibe_and_hover_actions() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = six_tracks();
        let state = sample_state(tracks);
        let liked = HashSet::new();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut width = 340.0;
        let mut win_actions = WindowActions::default();
        let hover_pt = pos2(1280.0 - 180.0, 140.0);

        let mut out = egui::FullOutput::default();
        for f in 0..2 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.25),
                    events: vec![egui::Event::PointerMoved(hover_pt)],
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
        }

        let heading_pos = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Hàng đợi" => Some((
                    t.pos.y,
                    t.galley
                        .job
                        .sections
                        .first()
                        .map_or(0.0, |s| s.format.font_id.size),
                )),
                _ => None,
            })
            .expect("Hàng đợi heading");
        assert!((heading_pos.1 - 20.0).abs() < 0.5, "expected 20px Bold heading");
        assert!(heading_pos.0 >= 14.0, "expected >=14px top breathing room");

        let auto_vibe_x = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Auto-Vibe" => Some(t.pos.x),
                _ => None,
            })
            .expect("Auto-Vibe label");
        // Label starts cleanly near left padding without a sparkle icon glyph preceding it.
        assert!((auto_vibe_x - (1280.0 - 340.0 + 12.0 + 8.0)).abs() < 2.0);
        assert!(!out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) => t.galley.job.text == "\u{e412}" || t.galley.job.text == "6",
            _ => false,
        }));
    }

    #[test]
    fn queue_header_single_row_aligns_with_titlebar_and_never_overlaps() {
        for (screen_w, drawer_w, classic_tb) in [
            (1280.0_f32, 340.0_f32, false),
            (1280.0, 260.0, false),
            (800.0, 260.0, false),
            (1280.0, 340.0, true),
            (1280.0, 260.0, true),
            (800.0, 260.0, true),
        ] {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(screen_w, 720.0));
            let panel = Rect::from_min_size(pos2(screen_w - drawer_w, 0.0), vec2(drawer_w, 640.0));
            let btn = titlebar_buttons_rect(screen, classic_tb);
            let hdr = compute_queue_header_layout(screen, panel, 14.0, classic_tb);

            assert!(hdr.header_rect.top() < btn.bottom());
            assert_eq!(hdr.trash_rect.size(), vec2(32.0, 32.0));
            assert_eq!(hdr.close_rect.size(), vec2(32.0, 32.0));
            assert!(hdr.title_rect.right() <= hdr.trash_rect.left() + 0.01);
            assert!(hdr.trash_rect.right() <= hdr.close_rect.left() + 0.01);
            assert!(hdr.close_rect.right() <= btn.left() + 0.01);
            assert!(hdr.auto_vibe_rect.top() >= btn.bottom() - 0.01);
        }

        for preset in PresetId::ALL {
            let t = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            assert_eq!(queue_drawer_surface(&t, false), (Color32::TRANSPARENT, Stroke::NONE));
        }
    }

    #[test]
    fn better_ytm_queue_row_hover_is_borderless_with_6px_gap_and_4px_bar() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = six_tracks();
        let state = sample_state(tracks);
        let liked = HashSet::new();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut width = 340.0;
        let mut win_actions = WindowActions::default();

        let settle_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                let _ = render_queue_drawer(
                    ctx,
                    &theme,
                    &state,
                    &liked,
                    &mut artwork,
                    true,
                    0.0,
                    &mut width,
                    &mut win_actions,
                );
            },
        );
        let title_y = |out: &egui::FullOutput, label: &str| -> f32 {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos.y),
                    _ => None,
                })
                .expect(label)
        };
        let y0 = title_y(&settle_out, "Queue Track 0");
        let y1 = title_y(&settle_out, "Queue Track 1");
        assert!(
            ((y1 - y0) - (64.0 + 6.0)).abs() < 0.5,
            "outer queue rows must have 6px vertical gap (stride 70), got {}",
            y1 - y0
        );

        let hover_pt = pos2(1280.0 - 170.0, y1 + 18.0);
        let mut hov_out = egui::FullOutput::default();
        for t in [0.2_f64, 0.5] {
            hov_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![egui::Event::PointerMoved(hover_pt)],
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
        }
        assert!(
            !hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => r.stroke != Stroke::NONE && r.rect.height() >= 50.0,
                _ => false,
            }),
            "hovered queue row must have zero border stroke"
        );
        assert!(
            hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    r.stroke == Stroke::NONE
                        && (r.rect.height() - 66.0).abs() < 1.0
                        && r.fill == crate::ui::color::unorm_white(theme.classic.row_look.hover_alpha)
                }
                _ => false,
            }),
            "Better-YTM hovered queue row must paint borderless translucent rect_filled"
        );
        assert!(
            hov_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Rect(r) => {
                    (r.rect.width() - 4.0).abs() < 0.1
                        && (r.rect.height() - 64.0).abs() < 0.5
                        && r.fill == Color32::WHITE
                }
                _ => false,
            }),
            "active queue row must keep 4px white left bar"
        );
    }

    #[test]
    fn queue_scroll_jump_highlights_only_current_pointer_row_with_zero_ghost_trail() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks: Vec<Track> = (0..20)
            .map(|i| Track {
                id: 1000 + i as u64,
                title: format!("Queue Track {i}"),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/{i}"),
                transcodings: Vec::new(),
            })
            .collect();
        let state = sample_state(tracks);
        let liked = HashSet::new();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut width = 340.0;
        let mut win_actions = WindowActions::default();

        let settle_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                let _ = render_queue_drawer(
                    ctx,
                    &theme,
                    &state,
                    &liked,
                    &mut artwork,
                    true,
                    0.0,
                    &mut width,
                    &mut win_actions,
                );
            },
        );
        let title_y = |out: &egui::FullOutput, label: &str| -> Option<f32> {
            out.shapes.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos.y),
                _ => None,
            })
        };
        let y2 = title_y(&settle_out, "Queue Track 2").expect("Queue Track 2 visible");
        let hover_pt = pos2(1280.0 - 170.0, y2 + 18.0);

        // Settle full hover on Queue Track 2 at offset 0.0.
        for t in [0.1_f64, 0.3] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![egui::Event::PointerMoved(hover_pt)],
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
        }

        // Helper returning center-Y of every non-current row hover pill painted in `out`.
        let non_current_hover_pills = |out: &egui::FullOutput| -> Vec<(Rect, Color32)> {
            let track0_y = title_y(out, "Queue Track 0");
            out.shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r)
                        if r.rect.width() >= 250.0
                            && (60.0..=72.0).contains(&r.rect.height())
                            && r.fill.a() > 0
                            && track0_y.is_none_or(|y0| !r.rect.contains(pos2(r.rect.center().x, y0 + 8.0))) =>
                    {
                        Some((r.rect, r.fill))
                    }
                    _ => None,
                })
                .collect()
        };

        let full_hover_fill = crate::ui::color::unorm_white(theme.classic.row_look.hover_alpha);

        let row_title_under_pointer = |out: &egui::FullOutput, pt: egui::Pos2| -> Option<String> {
            out.shapes.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Text(t)
                    if t.galley.job.text.starts_with("Queue Track ")
                        && (pt.y - t.pos.y) >= -14.0
                        && (pt.y - t.pos.y) <= 50.0 =>
                {
                    Some(t.galley.job.text.clone())
                }
                _ => None,
            })
        };

        // 1) Continuous fast wheel scrolling across rows: when pointer sits inside a row, ONLY that
        //    single row paints a full-alpha hover pill; when pointer falls in the 6px inter-row gap,
        //    ZERO rows paint a hover pill (zero ghost/afterimage trail).
        let mut seen_rows = Vec::new();
        for idx in 0..8 {
            let t = 0.316 + f64::from(idx) * 0.008;
            let mut evs = vec![egui::Event::PointerMoved(hover_pt)];
            if idx % 2 == 0 {
                evs.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -160.0),
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: evs,
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            let pills = non_current_hover_pills(&out);
            if let Some(cur_title) = row_title_under_pointer(&out, hover_pt) {
                seen_rows.push(cur_title.clone());
                assert_eq!(
                    pills.len(),
                    1,
                    "expected ONLY the single row ({cur_title}) under pointer to paint a hover pill at t={t:.3}, got {pills:?}"
                );
                assert!(
                    pills[0].0.contains(hover_pt),
                    "hovered pill {:?} must contain pointer {:?} ({cur_title})",
                    pills[0].0,
                    hover_pt
                );
                assert_eq!(pills[0].1, full_hover_fill);
            } else {
                assert!(
                    pills.is_empty(),
                    "pointer in 6px inter-row gap at t={t:.3} must have ZERO ghost hover pills, got {pills:?}"
                );
            }
        }
        assert!(
            seen_rows.iter().any(|r| r != "Queue Track 2"),
            "fast wheel burst must scroll past Queue Track 2, saw {seen_rows:?}"
        );

        // 2) Instant large scroll-offset jumps (+420px so previously hovered row is culled
        //    off-screen, then back to 0px): zero ghost trail on both jumps.
        let queue_scroll_id = ctx
            .data(|d| d.get_temp::<Id>(Id::new("bong_queue_drawer_scroll_id")))
            .expect("queue scroll id recorded");
        for (t, jump_y, expected_row) in [
            (0.420_f64, 420.0_f32, "Queue Track 8"),
            (0.428_f64, 0.0_f32, "Queue Track 2"),
        ] {
            ctx.input_mut(|i| {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
                i.raw_scroll_delta = egui::Vec2::ZERO;
            });
            let mut st = egui::scroll_area::State::load(&ctx, queue_scroll_id).unwrap_or_default();
            st.offset.y = jump_y;
            st.store(&ctx, queue_scroll_id);

            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![egui::Event::PointerMoved(hover_pt)],
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            let cur_title = row_title_under_pointer(&out, hover_pt).expect("row under pointer");
            assert_eq!(cur_title, expected_row);
            let pills = non_current_hover_pills(&out);
            assert_eq!(
                pills.len(),
                1,
                "expected ONLY {expected_row} highlighted after instant jump to {jump_y}, got {pills:?}"
            );
            assert!(pills[0].0.contains(hover_pt));
            assert_eq!(pills[0].1, full_hover_fill);
        }
    }

    #[test]
    fn queue_drawer_never_emits_frosted_glass_in_docked_or_floating_mode() {
        use crate::ui::classic::preset::FrostedGlassRequest;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = sample_state(vec![Track {
            id: 42,
            title: "No Blur Queue Track".into(),
            artist: "Bông".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/42".into(),
            transcodings: Vec::new(),
        }]);
        let liked = HashSet::new();

        for preset in [PresetId::AppleMusicRefine, PresetId::Clarity, PresetId::Spicy] {
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    theme_mode: ThemeMode::Dark,
                    glass_on: true,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            for screen_w in [860.0_f32, 1280.0_f32] {
                let ctx = egui::Context::default();
                configure_vietnamese_fonts(&ctx);
                let mut width = 340.0;
                let mut win_actions = WindowActions::default();
                let mut out = egui::FullOutput::default();
                for f in 0..3 {
                    out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                egui::Pos2::ZERO,
                                vec2(screen_w, 720.0),
                            )),
                            time: Some(f as f64 * 0.5),
                            ..Default::default()
                        },
                        |ctx| {
                            let _ = render_queue_drawer(
                                ctx,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                true,
                                80.0,
                                &mut width,
                                &mut win_actions,
                            );
                        },
                    );
                }
                let glass_count = out
                    .shapes
                    .iter()
                    .filter(|cs| match &cs.shape {
                        egui::Shape::Callback(cb) => {
                            cb.callback.downcast_ref::<FrostedGlassRequest>().is_some()
                        }
                        _ => false,
                    })
                    .count();
                assert_eq!(
                    glass_count, 0,
                    "Queue Drawer ({preset:?}, w={screen_w}) must emit 0 Dual Kawase blur passes"
                );
            }
        }
    }

    #[test]
    fn queue_row_artist_click_triggers_artist_navigation_without_playing_row() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_appearance(
            &AppearanceConfig::default(),
            None,
            Color32::WHITE,
            false,
        );
        let track = Track {
            id: 77,
            title: "Queue Song".into(),
            artist: "Queue Artist".into(),
            duration_ms: 195_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/queue-artist/queue-song".into(),
            transcodings: Vec::new(),
        };
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0));

        let mut run_row = |time: f64, events: Vec<egui::Event>| {
            let mut outcome = None;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        outcome = Some(render_queue_track_row(
                            ui,
                            &theme,
                            &mut artwork,
                            ("test_q_row", track.id),
                            &track,
                            360.0,
                            false,
                            false,
                            false,
                            true,
                        ));
                    });
                },
            );
            (out, outcome.expect("outcome"))
        };

        let (settled, _) = run_row(0.0, Vec::new());
        let artist_pt = settled
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Queue Artist" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("Queue Artist text");

        let _ = run_row(
            0.1,
            vec![
                egui::Event::PointerMoved(artist_pt),
                egui::Event::PointerButton {
                    pos: artist_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, click_out) = run_row(
            0.12,
            vec![egui::Event::PointerButton {
                pos: artist_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(click_out.artist_clicked);
        assert!(!click_out.row_clicked);

        let mut actions = ViewsActions::default();
        apply_queue_row_outcome(click_out, &track, 0, None, &mut actions);
        assert_eq!(
            actions.open_artist_by_name,
            Some((track.artist.clone(), track.permalink_url.clone()))
        );
        assert!(actions.play_queue_index.is_none());
    }
}
