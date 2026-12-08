use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Order, PointerButton,
    Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2,
};
use winit::window::ResizeDirection;

use crate::ui::icons;
use crate::ui::search_bar::{
    SEARCH_PILL_MAX_WIDTH, SEARCH_PILL_MIN_WIDTH, SearchBarAction, SearchBarState,
    render_search_bar,
};
use crate::ui::theme::{BongTheme, display_font_id};
use crate::ui::{MascotSlots, NavDestination, WindowActions};

pub const TOP_BAR_HEIGHT: f32 = 58.0;
const NOTCH_H: f32 = 32.0;
const NOTCH_BTN_W: f32 = 30.0;
const NOTCH_BTN_H: f32 = 24.0;
const NOTCH_TOP: f32 = 3.0;
const NOTCH_GAP: f32 = 2.0;
const NOTCH_PAD_EDGE: f32 = 3.0;
const NOTCH_PAD_IN: f32 = 8.0;
const NOTCH_FLARE: f32 = 8.0;
const NOTCH_W: f32 = NOTCH_PAD_IN + NOTCH_BTN_W * 3.0 + NOTCH_GAP * 2.0 + NOTCH_PAD_EDGE;
const NOTCH_CURVE: u8 = 14;
const NOTCH_BUTTON_RADIUS: u8 = 7;
const WINDOW_CORNER_RADIUS: u8 = 8;
const RESIZE_EDGE_PX: f32 = 6.0;
const RESIZE_CORNER_PX: f32 = 8.0;

pub const NAV_RAIL_ITEMS: [(NavDestination, &str); 4] = [
    (NavDestination::Home, "Trang chủ"),
    (NavDestination::Explore, "Khám phá"),
    (NavDestination::Library, "Thư viện"),
    (NavDestination::Settings, "Cài đặt"),
];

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

#[allow(clippy::too_many_arguments)]
pub fn render_top_bar(
    ctx: &egui::Context,
    theme: &BongTheme,
    rail_expanded: &mut bool,
    search_state: &mut SearchBarState,
    is_searching: bool,
    window_maximized: bool,
    mascot_slots: &mut MascotSlots,
    actions: &mut WindowActions,
) -> (SearchBarAction, Option<Duration>, bool, bool) {
    let mut search_action = SearchBarAction::None;
    let mut debounce_repaint: Option<Duration> = None;
    let mut go_home = false;
    let mut hamburger_animating = false;

    egui::TopBottomPanel::top("bong_top_bar")
        .exact_height(TOP_BAR_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(theme.panel_fill(theme.surface))
                .stroke(Stroke::NONE)
                .inner_margin(Margin {
                    left: 14,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            let screen = ctx.screen_rect();
            let px = 1.0 / ui.ctx().pixels_per_point().max(1.0);
            let snap_scalar = |v: f32| (v / px).round() * px;
            let snap_pt = |p: Pos2| {
                pos2(
                    (p.x / px).round() * px + px * 0.5,
                    (p.y / px).round() * px + px * 0.5,
                )
            };

            let notch_left = snap_scalar(screen.right() - NOTCH_W);
            let notch_body = Rect::from_min_max(
                pos2(notch_left, screen.top()),
                pos2(screen.right(), snap_scalar(screen.top() + NOTCH_H)),
            );
            let content_right = (notch_body.left() - NOTCH_FLARE - 16.0).max(panel_rect.left());
            let content_rect = Rect::from_min_max(
                panel_rect.min,
                pos2(content_right, panel_rect.bottom()),
            );

            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(content_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // Hamburger toggle for 64px <-> 200px nav rail (centered on 32px collapsed rail axis)
                    let (menu_rect, menu_resp) =
                        ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                    if menu_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter().circle_filled(
                            menu_rect.center(),
                            17.0,
                            theme.secondary_container,
                        );
                    }
                    let open_t = ctx.animate_bool_with_time(
                        egui::Id::new("bong_hamburger_morph"),
                        *rail_expanded,
                        0.18,
                    );
                    hamburger_animating = open_t > 0.001 && open_t < 0.999;
                    icons::paint_hamburger_icon(
                        ui.painter(),
                        menu_rect.center(),
                        17.0,
                        open_t,
                        theme.on_surface,
                    );
                    if menu_resp.clicked() {
                        *rail_expanded = !*rail_expanded;
                        ctx.request_repaint();
                    }

                    // Mascot Slot #1 (reserved transparent anchor beside "Bông")
                    let (slot_rect, _) =
                        ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    mascot_slots.top_left_rect = Some(slot_rect);

                    let title_font = display_font_id(18.0);
                    let title_w = ui
                        .painter()
                        .layout_no_wrap("Bông".to_owned(), title_font.clone(), theme.on_surface)
                        .size()
                        .x
                        .ceil();
                    let (title_rect, title_resp) =
                        ui.allocate_exact_size(vec2(title_w, 34.0), Sense::click());
                    if title_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    ui.painter().text(
                        pos2(title_rect.left(), title_rect.center().y - 1.0),
                        egui::Align2::LEFT_CENTER,
                        "Bông",
                        title_font,
                        theme.on_surface,
                    );
                    if title_resp.clicked() {
                        go_home = true;
                    }

                    // Keep clear separation from the 200px left Nav Rail and the right window notch.
                    let cursor_x = ui.cursor().min.x;
                    let min_search_left = (screen.left() + 220.0).max(cursor_x + 20.0);
                    let max_fit_w = (content_rect.right() - min_search_left - 16.0).max(160.0);
                    let search_w = (screen.width() * 0.44)
                        .clamp(SEARCH_PILL_MIN_WIDTH, SEARCH_PILL_MAX_WIDTH)
                        .min(max_fit_w);
                    let extra_space = (content_rect.right() - min_search_left - search_w).max(0.0);
                    let side_drag_w =
                        ((min_search_left - cursor_x).max(12.0) + extra_space * 0.35).max(12.0);
                    let (_, drag_left) = ui.allocate_exact_size(
                        vec2(side_drag_w, TOP_BAR_HEIGHT),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_left, actions);

                    // Search pill bar (height 40px, radius 20px, width 360..=520px) + dropdown
                    let (act, deb) =
                        render_search_bar(ui, ctx, theme, search_state, is_searching, search_w);
                    search_action = act;
                    debounce_repaint = deb;

                    // Clean drag spacer right of search bar up to notch flare margin
                    let rem_w = ui.available_width().max(8.0);
                    let (_, drag_right) = ui.allocate_exact_size(
                        vec2(rem_w, TOP_BAR_HEIGHT),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_right, actions);
                },
            );

            // Window-drag strip directly beneath the 32px top-right notch inside the 58px header.
            if panel_rect.bottom() > notch_body.bottom() + 1.0 {
                let under_notch = Rect::from_min_max(
                    pos2(content_right, notch_body.bottom()),
                    pos2(screen.right(), panel_rect.bottom()),
                );
                let drag_under = ui.interact(
                    under_notch,
                    ui.make_persistent_id("bong_top_bar_under_notch_drag"),
                    Sense::click_and_drag(),
                );
                handle_drag_response(&drag_under, actions);
            }

            // Flush top-right window control notch + 12-segment concave top-left fillet.
            let notch_fill = theme.panel_fill(theme.surface_container);
            let outer_ne_radius = if window_maximized {
                0
            } else {
                WINDOW_CORNER_RADIUS
            };
            let notch_radius = CornerRadius {
                nw: 0,
                ne: outer_ne_radius,
                sw: NOTCH_CURVE,
                se: 0,
            };
            paint_notch_top_left_fillet(ui.painter(), notch_body, screen.top(), notch_fill, px);
            ui.painter()
                .rect_filled(notch_body, notch_radius, notch_fill);

            let buttons_left = notch_body.left() + NOTCH_PAD_IN;
            let btn_top = snap_scalar(screen.top() + NOTCH_TOP);
            for idx in 0..3usize {
                let x0 = snap_scalar(buttons_left + idx as f32 * (NOTCH_BTN_W + NOTCH_GAP));
                let pill_rect = Rect::from_min_size(
                    pos2(x0, btn_top),
                    vec2(NOTCH_BTN_W, NOTCH_BTN_H),
                );
                let hit_rect = Rect::from_min_max(
                    pos2(pill_rect.left(), screen.top()),
                    pos2(
                        if idx == 2 {
                            screen.right()
                        } else {
                            pill_rect.right()
                        },
                        notch_body.bottom(),
                    ),
                );
                let id = ui.make_persistent_id(("bong_win_ctrl", idx));
                let resp = ui.interact(hit_rect, id, Sense::click());
                let hovered = resp.hovered();
                let down = resp.is_pointer_button_down_on();
                if hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }

                let h = ui
                    .ctx()
                    .animate_bool_with_time(id.with("h"), hovered || down, 0.10);
                if h > 0.001 {
                    let btn_fill = if idx == 2 {
                        let base = if down {
                            Color32::from_rgb(0xB8, 0x0F, 0x1D)
                        } else {
                            Color32::from_rgb(0xE8, 0x11, 0x23)
                        };
                        base.gamma_multiply(h)
                    } else {
                        let base = if down {
                            theme.surface_container_highest
                        } else {
                            theme.surface_container_high
                        };
                        base.gamma_multiply(h)
                    };
                    ui.painter().rect_filled(
                        pill_rect,
                        CornerRadius::same(NOTCH_BUTTON_RADIUS),
                        btn_fill,
                    );
                }

                let fg = if idx == 2 {
                    lerp_color(theme.on_surface_variant, Color32::WHITE, h)
                } else {
                    lerp_color(theme.on_surface_variant, theme.on_surface, h)
                };
                let stroke = Stroke::new(1.0_f32, fg);
                let c = pill_rect.center();

                match idx {
                    0 => {
                        ui.painter().line_segment(
                            [snap_pt(c + vec2(-4.5, 0.0)), snap_pt(c + vec2(4.5, 0.0))],
                            stroke,
                        );
                        if resp.clicked() {
                            actions.minimize = true;
                        }
                    }
                    1 => {
                        if window_maximized {
                            let front = Rect::from_min_max(
                                snap_pt(c + vec2(-4.5, -2.5)),
                                snap_pt(c + vec2(2.5, 4.5)),
                            );
                            ui.painter().rect_stroke(
                                front,
                                CornerRadius::same(1),
                                stroke,
                                StrokeKind::Middle,
                            );
                            let back_tl = snap_pt(c + vec2(-2.5, -4.5));
                            let back_tr = snap_pt(c + vec2(4.5, -4.5));
                            let back_br = snap_pt(c + vec2(4.5, 2.5));
                            ui.painter().line_segment([back_tl, back_tr], stroke);
                            ui.painter().line_segment([back_tr, back_br], stroke);
                        } else {
                            let sq = Rect::from_min_max(
                                snap_pt(c + vec2(-4.5, -4.5)),
                                snap_pt(c + vec2(4.5, 4.5)),
                            );
                            ui.painter().rect_stroke(
                                sq,
                                CornerRadius::same(2),
                                stroke,
                                StrokeKind::Middle,
                            );
                        }
                        if resp.clicked() {
                            actions.toggle_maximize = true;
                        }
                    }
                    _ => {
                        ui.painter().line_segment(
                            [snap_pt(c + vec2(-4.5, -4.5)), snap_pt(c + vec2(4.5, 4.5))],
                            stroke,
                        );
                        ui.painter().line_segment(
                            [snap_pt(c + vec2(4.5, -4.5)), snap_pt(c + vec2(-4.5, 4.5))],
                            stroke,
                        );
                        if resp.clicked() {
                            actions.close = true;
                        }
                    }
                }
            }
        });

    (
        search_action,
        debounce_repaint,
        go_home,
        hamburger_animating,
    )
}

fn paint_notch_top_left_fillet(
    painter: &egui::Painter,
    notch_body: Rect,
    screen_top: f32,
    fill: Color32,
    aa_px: f32,
) {
    const SEGMENTS: usize = 12;
    let body_left = notch_body.left();
    let arc_center = pos2(body_left - NOTCH_FLARE, screen_top + NOTCH_FLARE);
    let apex = pos2(body_left, screen_top);
    let aa = aa_px.max(0.75);

    let mut mesh = Mesh::default();
    mesh.colored_vertex(apex, fill);

    for i in 0..=SEGMENTS {
        let t = i as f32 / SEGMENTS as f32;
        let theta = -std::f32::consts::FRAC_PI_2 * (1.0 - t);
        let radial = vec2(theta.cos(), theta.sin());
        let inner = arc_center + radial * NOTCH_FLARE;
        let outer = inner - radial * aa;
        mesh.colored_vertex(inner, fill);
        mesh.colored_vertex(outer, Color32::TRANSPARENT);
    }

    for i in 0..SEGMENTS {
        let inner_curr = 1 + (i * 2) as u32;
        let outer_curr = inner_curr + 1;
        let inner_next = inner_curr + 2;
        let outer_next = inner_curr + 3;

        mesh.add_triangle(0, inner_curr, inner_next);
        mesh.add_triangle(inner_curr, outer_curr, outer_next);
        mesh.add_triangle(inner_curr, outer_next, inner_next);
    }

    painter.add(mesh);
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

fn handle_drag_response(resp: &egui::Response, actions: &mut WindowActions) {
    if resp.double_clicked() {
        actions.toggle_maximize = true;
    } else if resp.drag_started_by(PointerButton::Primary) {
        actions.start_drag = true;
    }
}

pub fn render_nav_rail(
    ctx: &egui::Context,
    theme: &BongTheme,
    rail_width: f32,
    active: &mut NavDestination,
) -> Option<NavDestination> {
    let mut switched = None;
    let label_alpha = ((rail_width - 96.0) / 60.0).clamp(0.0, 1.0);
    let show_tooltip = rail_width < 120.0;

    egui::SidePanel::left("bong_nav_rail")
        .resizable(false)
        .exact_width(rail_width)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(theme.panel_fill(theme.surface_container_low))
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(10, 12)),
        )
        .show(ctx, |ui| {
            for (dest, label) in NAV_RAIL_ITEMS {
                let is_active = *active == dest;
                let row_w = ui.available_width();
                let (row_rect, resp) =
                    ui.allocate_exact_size(vec2(row_w, 42.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }

                if is_active {
                    ui.painter().rect_filled(
                        row_rect,
                        CornerRadius::same(21),
                        theme.secondary_container,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(
                        row_rect,
                        CornerRadius::same(21),
                        theme.surface_container,
                    );
                }

                let fg = if is_active {
                    theme.primary
                } else if resp.hovered() {
                    theme.on_surface
                } else {
                    theme.on_surface_variant
                };
                let icon_center = pos2(row_rect.left() + 22.0, row_rect.center().y);
                draw_nav_icon(ui.painter(), dest, icon_center, fg);

                if label_alpha > 0.02 {
                    let text_color = if is_active {
                        theme.on_secondary_container
                    } else {
                        fg
                    }
                    .gamma_multiply(label_alpha);
                    ui.painter().text(
                        pos2(row_rect.left() + 44.0, row_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(14.0),
                        text_color,
                    );
                }
                if show_tooltip {
                    resp.clone().on_hover_text(label);
                }

                if resp.clicked() && *active != dest {
                    *active = dest;
                    switched = Some(dest);
                }
                ui.add_space(4.0);
            }
        });

    switched
}

fn draw_nav_icon(
    painter: &egui::Painter,
    dest: NavDestination,
    c: egui::Pos2,
    fg: egui::Color32,
) {
    let stroke = Stroke::new(1.6_f32, fg);
    match dest {
        NavDestination::Home => {
            painter.line_segment([c + vec2(-7.0, -1.0), c + vec2(0.0, -7.0)], stroke);
            painter.line_segment([c + vec2(0.0, -7.0), c + vec2(7.0, -1.0)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(c + vec2(-5.0, -1.0), c + vec2(5.0, 6.5)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        NavDestination::Explore => {
            icons::paint_explore_icon(painter, c, 16.0, fg);
        }
        NavDestination::Search => {
            painter.circle_stroke(c + vec2(-1.5, -1.5), 5.0, stroke);
            painter.line_segment([c + vec2(2.2, 2.2), c + vec2(6.5, 6.5)], stroke);
        }
        NavDestination::Library => {
            for dy in [-4.5_f32, 0.0, 4.5] {
                painter.circle_filled(c + vec2(-5.5, dy), 1.3, fg);
                painter.line_segment([c + vec2(-2.0, dy), c + vec2(6.5, dy)], stroke);
            }
        }
        NavDestination::Settings => {
            painter.circle_stroke(c, 5.2, stroke);
            painter.circle_filled(c, 1.8, fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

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
        assert_eq!(hit_test_resize_direction(screen, pos2(500.0, 350.0)), None);
    }

    #[test]
    fn foreground_ne_corner_wins_over_top_right_close_button() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let ne_pos = pos2(screen.right() - 2.0, screen.top() + 2.0);
        let mut search_state = SearchBarState::default();
        let mut rail_expanded = false;
        let mut mascot_slots = MascotSlots::default();

        // Frame 1: lay out top bar + foreground resize areas with pointer hovering NE corner.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(ne_pos)],
                ..Default::default()
            },
            |ctx| {
                let mut actions = WindowActions::default();
                let _ = render_top_bar(
                    ctx,
                    &theme,
                    &mut rail_expanded,
                    &mut search_state,
                    false,
                    false,
                    &mut mascot_slots,
                    &mut actions,
                );
                handle_edge_resize_hit_targets(ctx, false, &mut actions);
            },
        );

        // Frame 2: press primary mouse button at NE corner.
        let mut actions = WindowActions::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(ne_pos),
                    egui::Event::PointerButton {
                        pos: ne_pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let _ = render_top_bar(
                    ctx,
                    &theme,
                    &mut rail_expanded,
                    &mut search_state,
                    false,
                    false,
                    &mut mascot_slots,
                    &mut actions,
                );
                handle_edge_resize_hit_targets(ctx, false, &mut actions);
            },
        );

        assert_eq!(actions.start_resize, Some(ResizeDirection::NorthEast));
        assert!(!actions.close);
        assert_eq!(output.platform_output.cursor_icon, CursorIcon::ResizeNeSw);
    }

    #[test]
    fn top_bar_assigns_mascot_slot_top_left_within_expected_dimensions() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let mut search_state = SearchBarState::default();
        let mut rail_expanded = false;
        let mut mascot_slots = MascotSlots::default();
        let mut actions = WindowActions::default();

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = render_top_bar(
                    ctx,
                    &theme,
                    &mut rail_expanded,
                    &mut search_state,
                    false,
                    false,
                    &mut mascot_slots,
                    &mut actions,
                );
            },
        );

        let slot_rect = mascot_slots
            .top_left_rect
            .expect("top_left_rect mascot slot should be populated");
        assert!((32.0..=36.0).contains(&slot_rect.width()));
        assert!((32.0..=36.0).contains(&slot_rect.height()));
    }

    #[test]
    fn nav_rail_items_contains_explore_and_excludes_search() {
        assert!(
            NAV_RAIL_ITEMS
                .iter()
                .any(|(dest, label)| *dest == NavDestination::Explore && *label == "Khám phá")
        );
        assert!(
            !NAV_RAIL_ITEMS
                .iter()
                .any(|(dest, _)| *dest == NavDestination::Search)
        );
    }
}
