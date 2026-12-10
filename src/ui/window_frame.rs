use egui::{CursorIcon, Order, PointerButton, Pos2, Rect, Sense, Vec2, pos2};
use winit::window::ResizeDirection;

use crate::ui::state::WindowActions;

const RESIZE_EDGE_PX: f32 = 4.0;
const RESIZE_CORNER_PX: f32 = 8.0;

pub fn hit_test_resize_direction(screen: Rect, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    if !screen.contains(pos) {
        return None;
    }

    let left_corner = pos.x <= screen.left() + RESIZE_CORNER_PX;
    let right_corner = pos.x >= screen.right() - RESIZE_CORNER_PX;
    let top_corner = pos.y <= screen.top() + RESIZE_CORNER_PX;
    let bottom_corner = pos.y >= screen.bottom() - RESIZE_CORNER_PX;

    match (left_corner, right_corner, top_corner, bottom_corner) {
        (true, _, true, _) => return Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => return Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => return Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => return Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        _ => {}
    }

    if pos.x <= screen.left() + RESIZE_EDGE_PX {
        Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
    } else if pos.x >= screen.right() - RESIZE_EDGE_PX {
        Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
    } else if pos.y <= screen.top() + RESIZE_EDGE_PX {
        Some((ResizeDirection::North, CursorIcon::ResizeVertical))
    } else if pos.y >= screen.bottom() - RESIZE_EDGE_PX {
        Some((ResizeDirection::South, CursorIcon::ResizeVertical))
    } else {
        None
    }
}

fn resize_zones(screen: Rect) -> [(&'static str, Rect, ResizeDirection, CursorIcon); 8] {
    [
        (
            "bong_resize_nw",
            Rect::from_min_max(
                screen.left_top(),
                pos2(
                    screen.left() + RESIZE_CORNER_PX,
                    screen.top() + RESIZE_CORNER_PX,
                ),
            ),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            "bong_resize_ne",
            Rect::from_min_max(
                pos2(screen.right() - RESIZE_CORNER_PX, screen.top()),
                pos2(screen.right(), screen.top() + RESIZE_CORNER_PX),
            ),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            "bong_resize_sw",
            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - RESIZE_CORNER_PX),
                pos2(screen.left() + RESIZE_CORNER_PX, screen.bottom()),
            ),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            "bong_resize_se",
            Rect::from_min_max(
                pos2(
                    screen.right() - RESIZE_CORNER_PX,
                    screen.bottom() - RESIZE_CORNER_PX,
                ),
                screen.right_bottom(),
            ),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            "bong_resize_w",
            Rect::from_min_max(
                pos2(screen.left(), screen.top() + RESIZE_CORNER_PX),
                pos2(
                    screen.left() + RESIZE_EDGE_PX,
                    screen.bottom() - RESIZE_CORNER_PX,
                ),
            ),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "bong_resize_e",
            Rect::from_min_max(
                pos2(
                    screen.right() - RESIZE_EDGE_PX,
                    screen.top() + RESIZE_CORNER_PX,
                ),
                pos2(screen.right(), screen.bottom() - RESIZE_CORNER_PX),
            ),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "bong_resize_n",
            Rect::from_min_max(
                pos2(screen.left() + RESIZE_CORNER_PX, screen.top()),
                pos2(
                    screen.right() - RESIZE_CORNER_PX,
                    screen.top() + RESIZE_EDGE_PX,
                ),
            ),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            "bong_resize_s",
            Rect::from_min_max(
                pos2(
                    screen.left() + RESIZE_CORNER_PX,
                    screen.bottom() - RESIZE_EDGE_PX,
                ),
                pos2(screen.right() - RESIZE_CORNER_PX, screen.bottom()),
            ),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
    ]
}

pub fn handle_edge_resize_hit_targets(
    ctx: &egui::Context,
    window_maximized: bool,
    actions: &mut WindowActions,
) {
    if window_maximized {
        return;
    }
    let screen = ctx.screen_rect();
    if screen.width() < RESIZE_CORNER_PX * 2.0 + 4.0
        || screen.height() < RESIZE_CORNER_PX * 2.0 + 4.0
    {
        return;
    }

    for (id_name, rect, dir, cursor) in resize_zones(screen) {
        egui::Area::new(egui::Id::new(id_name))
            .order(Order::Foreground)
            .interactable(true)
            .movable(false)
            .constrain(false)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (_, resp) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(cursor);
                    if ctx.input(|i| i.pointer.primary_pressed()) {
                        actions.start_resize = Some(dir);
                    }
                }
            });
    }

    if actions.start_resize.is_none() {
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if let Some((dir, cursor)) = hit_test_resize_direction(screen, pos) {
                ctx.set_cursor_icon(cursor);
                if ctx.input(|i| i.pointer.primary_pressed()) {
                    actions.start_resize = Some(dir);
                }
            }
        }
    }
}

pub fn handle_drag_response(resp: &egui::Response, actions: &mut WindowActions) {
    if resp.double_clicked() {
        actions.toggle_maximize = true;
    } else if resp.drag_started_by(PointerButton::Primary) {
        actions.start_drag = true;
    }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn hit_test_resize_prioritizes_all_four_corners_over_edges() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));

        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 2.0)),
            Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 2.0)),
            Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 698.0)),
            Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 698.0)),
            Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
        );

        assert_eq!(
            hit_test_resize_direction(screen, pos2(500.0, 2.0)),
            Some((ResizeDirection::North, CursorIcon::ResizeVertical))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(500.0, 698.0)),
            Some((ResizeDirection::South, CursorIcon::ResizeVertical))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 350.0)),
            Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 350.0)),
            Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
        );
        assert_eq!(hit_test_resize_direction(screen, pos2(995.0, 350.0)), None);
        assert_eq!(hit_test_resize_direction(screen, pos2(500.0, 350.0)), None);
    }
}
