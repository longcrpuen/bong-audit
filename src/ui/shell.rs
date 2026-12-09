use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Order, PointerButton,
    Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2,
};
use winit::window::ResizeDirection;

use crate::ui::icons;
use crate::ui::preset::{NavIndicatorStyle, SidebarStyle};
use crate::ui::search_bar::{
    SEARCH_PILL_MAX_WIDTH, SEARCH_PILL_MIN_WIDTH, SearchBarAction, SearchBarState,
    render_search_bar,
};
use crate::ui::theme::{
    BongTheme, attenuate_wash_color, display_font_id, hct_tone_color, medium, regular, rgb_to_hct,
};
use crate::ui::{MascotSlots, NavDestination, WindowActions};

pub const TOP_BAR_HEIGHT: f32 = 58.0;
pub const TOP_FADE_BAND_H: f32 = 18.0;
pub const CLASSIC_BTN_W: f32 = 46.0;
pub const NOTCH_FILL: Color32 = Color32::from_black_alpha(107);
const NOTCH_H: f32 = 32.0;
pub const NOTCH_HEIGHT: f32 = NOTCH_H;
const NOTCH_BTN_W: f32 = 30.0;
const NOTCH_BTN_H: f32 = 24.0;
const NOTCH_TOP: f32 = 3.0;
const NOTCH_GAP: f32 = 2.0;
const NOTCH_PAD_EDGE: f32 = 3.0;
const NOTCH_PAD_IN: f32 = 8.0;
const NOTCH_FLARE: f32 = 8.0;
const NOTCH_W: f32 = NOTCH_PAD_IN + NOTCH_BTN_W * 3.0 + NOTCH_GAP * 2.0 + NOTCH_PAD_EDGE;
pub const NOTCH_TOTAL_W: f32 = NOTCH_W + NOTCH_FLARE;
const NOTCH_CURVE: u8 = 14;
const NOTCH_BUTTON_RADIUS: u8 = 7;
const WINDOW_CORNER_RADIUS: u8 = 8;
const RESIZE_EDGE_PX: f32 = 6.0;
const RESIZE_CORNER_PX: f32 = 8.0;

/// Computes `(search_left_x, search_width)` either centered on `screen.center().x`
/// or left-aligned at `left_edge`, clamped cleanly between `left_edge` and `right_edge`.
pub fn search_box_layout_aligned(
    screen: Rect,
    left_edge: f32,
    right_edge: f32,
    centered: bool,
) -> (f32, f32) {
    let avail = (right_edge - left_edge).max(160.0);
    let width = (screen.width() * 0.44)
        .clamp(SEARCH_PILL_MIN_WIDTH, SEARCH_PILL_MAX_WIDTH)
        .min(avail);
    let x = if centered {
        let ideal_x = screen.center().x - width * 0.5;
        let max_x = (right_edge - width).max(left_edge);
        ideal_x.clamp(left_edge, max_x)
    } else {
        left_edge
    };
    (x, width)
}

/// Returns the 3 flat Windows-standard `46px`-wide full-height titlebar button rects
/// (`[Minimize, Maximize, Close]`) flush at the top-right of `screen`.
pub fn classic_titlebar_button_rects(screen: Rect) -> [Rect; 3] {
    let total_w = CLASSIC_BTN_W * 3.0;
    let start_x = screen.right() - total_w;
    [
        Rect::from_min_size(pos2(start_x, screen.top()), vec2(CLASSIC_BTN_W, TOP_BAR_HEIGHT)),
        Rect::from_min_size(
            pos2(start_x + CLASSIC_BTN_W, screen.top()),
            vec2(CLASSIC_BTN_W, TOP_BAR_HEIGHT),
        ),
        Rect::from_min_size(
            pos2(start_x + CLASSIC_BTN_W * 2.0, screen.top()),
            vec2(CLASSIC_BTN_W, TOP_BAR_HEIGHT),
        ),
    ]
}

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
    let hamburger_animating = false;

    let screen = ctx.screen_rect();
    let px = 1.0 / ctx.pixels_per_point().max(1.0);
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
    let classic_rects = classic_titlebar_button_rects(screen);

    egui::TopBottomPanel::top("bong_top_bar")
        .exact_height(TOP_BAR_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(if theme.glass_on && theme.classic.sidebar == SidebarStyle::Glass {
                    theme.panel_fill(theme.surface)
                } else {
                    theme.surface_container_low
                })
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
            let controls_clearance_right = if theme.classic_titlebar {
                classic_rects[0].left() - 12.0
            } else {
                notch_body.left() - NOTCH_FLARE - 16.0
            };
            let docked_right_limit = if panel_rect.right() < screen.right() - 1.0 {
                panel_rect.right() - 12.0
            } else {
                controls_clearance_right
            };
            let content_right = docked_right_limit
                .min(controls_clearance_right)
                .max(panel_rect.left());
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

                    // Hamburger toggle for 64px <-> 200px nav rail (3 symmetric rounded bars)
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
                    icons::paint_hamburger_icon(ui.painter(), menu_rect.center(), theme.on_surface);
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

                    // Center the search pill against `screen.center().x`, clamped between
                    // the left Nav Rail / wordmark and the right notch flare margin.
                    let brand_right = title_rect.right();
                    let left_edge = (screen.left() + 216.0).max(brand_right + 16.0);
                    let right_edge = content_rect.right();
                    let search_domain = Rect::from_min_max(
                        pos2(screen.left(), screen.top()),
                        pos2(panel_rect.right(), screen.bottom()),
                    );
                    let (search_x, search_w) = search_box_layout_aligned(
                        search_domain,
                        left_edge,
                        right_edge,
                        theme.centered_search_bar,
                    );

                    if search_x > brand_right + 4.0 {
                        let drag_left_rect = Rect::from_min_max(
                            pos2(brand_right + 4.0, panel_rect.top()),
                            pos2(search_x, panel_rect.bottom()),
                        );
                        let drag_left = ui.interact(
                            drag_left_rect,
                            ui.make_persistent_id("bong_top_bar_drag_left"),
                            Sense::click_and_drag(),
                        );
                        handle_drag_response(&drag_left, actions);
                    }

                    let search_rect = Rect::from_min_size(
                        pos2(search_x, panel_rect.top()),
                        vec2(search_w, TOP_BAR_HEIGHT),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(search_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            let (act, deb) = render_search_bar(
                                ui,
                                ctx,
                                theme,
                                search_state,
                                is_searching,
                                search_w,
                            );
                            search_action = act;
                            debounce_repaint = deb;
                        },
                    );

                    let search_right = search_x + search_w;
                    if content_rect.right() > search_right + 4.0 {
                        let drag_right_rect = Rect::from_min_max(
                            pos2(search_right + 4.0, panel_rect.top()),
                            pos2(content_rect.right(), panel_rect.bottom()),
                        );
                        let drag_right = ui.interact(
                            drag_right_rect,
                            ui.make_persistent_id("bong_top_bar_drag_right"),
                            Sense::click_and_drag(),
                        );
                        handle_drag_response(&drag_right, actions);
                    }
                },
            );

            // Window-drag strip directly beneath the 32px top-right notch inside the 58px header.
            if !theme.classic_titlebar {
                let under_right = panel_rect.right();
                let under_left = content_right.min(under_right);
                if panel_rect.bottom() > notch_body.bottom() + 1.0 && under_right > under_left + 1.0
                {
                    let under_notch = Rect::from_min_max(
                        pos2(under_left, notch_body.bottom()),
                        pos2(under_right, panel_rect.bottom()),
                    );
                    let drag_under = ui.interact(
                        under_notch,
                        ui.make_persistent_id("bong_top_bar_under_notch_drag"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_under, actions);
                }
            }
        });

    if theme.classic_titlebar {
        render_classic_window_buttons(ctx, theme, screen, classic_rects, window_maximized, snap_pt, actions);
    } else {
        // Render top-right window control notch on `Order::Foreground` so its `0.42` black cutout fill
        // floats and blends naturally over full-bleed Now Playing (`y = 0.0`) as well as the Top Bar.
        let notch_area_left = (notch_body.left() - NOTCH_FLARE - 2.0).max(screen.left());
        let notch_area_rect = Rect::from_min_max(
            pos2(notch_area_left, screen.top()),
            pos2(screen.right(), notch_body.bottom()),
        );
        let notch_gfx_painter = ctx.layer_painter(egui::LayerId::new(
            Order::Foreground,
            egui::Id::new("bong_window_control_notch_gfx"),
        ));
        egui::Area::new(egui::Id::new("bong_window_control_notch"))
            .order(Order::Foreground)
            .movable(false)
            .constrain(false)
            .default_size(notch_area_rect.size())
            .fixed_pos(notch_area_rect.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(notch_area_rect);
                let _ = ui.allocate_exact_size(notch_area_rect.size(), Sense::empty());

                let notch_fill = if theme.is_light {
                    Color32::from_black_alpha(26)
                } else {
                    NOTCH_FILL
                };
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
                paint_notch_top_left_fillet(
                    &notch_gfx_painter,
                    notch_body,
                    screen.top(),
                    notch_fill,
                    px,
                );
                notch_gfx_painter.rect_filled(notch_body, notch_radius, notch_fill);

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

                    let h = crate::ui::theme::anim_bool_timed(
                        ui.ctx(),
                        id.with("h"),
                        hovered || down,
                        theme.scaled_anim_secs(0.10),
                    );
                    if h > 0.001 {
                        let btn_fill = if idx == 2 {
                            let base = if down {
                                Color32::from_rgb(0xB8, 0x0F, 0x1D)
                            } else {
                                Color32::from_rgb(0xE8, 0x11, 0x23)
                            };
                            base.gamma_multiply(h)
                        } else {
                            let base = if theme.is_light {
                                if down {
                                    Color32::from_black_alpha(36)
                                } else {
                                    Color32::from_black_alpha(20)
                                }
                            } else if down {
                                Color32::from_white_alpha(44)
                            } else {
                                Color32::from_white_alpha(26)
                            };
                            base.gamma_multiply(h)
                        };
                        notch_gfx_painter.rect_filled(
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
                    paint_window_ctrl_glyph(
                        &notch_gfx_painter,
                        idx,
                        pill_rect.center(),
                        fg,
                        window_maximized,
                        &snap_pt,
                    );
                    match idx {
                        0 if resp.clicked() => actions.minimize = true,
                        1 if resp.clicked() => actions.toggle_maximize = true,
                        2 if resp.clicked() => actions.close = true,
                        _ => {}
                    }
                }
            });
    }

    (
        search_action,
        debounce_repaint,
        go_home,
        hamburger_animating,
    )
}

fn render_classic_window_buttons(
    ctx: &egui::Context,
    theme: &BongTheme,
    screen: Rect,
    rects: [Rect; 3],
    window_maximized: bool,
    snap_pt: impl Fn(Pos2) -> Pos2,
    actions: &mut WindowActions,
) {
    let area_rect = Rect::from_min_max(rects[0].min, pos2(screen.right(), rects[2].bottom()));
    let gfx = ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::new("bong_classic_titlebar_gfx"),
    ));
    egui::Area::new(egui::Id::new("bong_classic_titlebar_area"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .default_size(area_rect.size())
        .fixed_pos(area_rect.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(area_rect);
            let _ = ui.allocate_exact_size(area_rect.size(), Sense::empty());
            for (idx, rect) in rects.into_iter().enumerate() {
                let id = ui.make_persistent_id(("bong_classic_win_ctrl", idx));
                let resp = ui.interact(rect, id, Sense::click());
                let hovered = resp.hovered();
                let down = resp.is_pointer_button_down_on();
                if hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = crate::ui::theme::anim_bool_timed(
                    ui.ctx(),
                    id.with("h"),
                    hovered || down,
                    theme.scaled_anim_secs(0.08),
                );
                if h > 0.001 {
                    let bg = if idx == 2 {
                        let base = if down {
                            Color32::from_rgb(0xB8, 0x0F, 0x1D)
                        } else {
                            Color32::from_rgb(0xE8, 0x11, 0x23)
                        };
                        base.gamma_multiply(h)
                    } else if theme.is_light {
                        Color32::from_black_alpha(if down { 32 } else { 18 }).gamma_multiply(h)
                    } else {
                        Color32::from_white_alpha(if down { 34 } else { 20 }).gamma_multiply(h)
                    };
                    gfx.rect_filled(rect, CornerRadius::ZERO, bg);
                }
                let fg = if idx == 2 {
                    lerp_color(theme.on_surface_variant, Color32::WHITE, h)
                } else {
                    lerp_color(theme.on_surface_variant, theme.on_surface, h)
                };
                paint_window_ctrl_glyph(&gfx, idx, rect.center(), fg, window_maximized, &snap_pt);
                match idx {
                    0 if resp.clicked() => actions.minimize = true,
                    1 if resp.clicked() => actions.toggle_maximize = true,
                    2 if resp.clicked() => actions.close = true,
                    _ => {}
                }
            }
        });
}

fn paint_window_ctrl_glyph(
    painter: &egui::Painter,
    idx: usize,
    c: Pos2,
    fg: Color32,
    window_maximized: bool,
    snap_pt: &impl Fn(Pos2) -> Pos2,
) {
    let stroke = Stroke::new(1.0_f32, fg);
    match idx {
        0 => {
            painter.line_segment(
                [snap_pt(c + vec2(-4.5, 0.0)), snap_pt(c + vec2(4.5, 0.0))],
                stroke,
            );
        }
        1 => {
            if window_maximized {
                let front = Rect::from_min_max(
                    snap_pt(c + vec2(-4.5, -2.5)),
                    snap_pt(c + vec2(2.5, 4.5)),
                );
                painter.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Middle);
                let back_tl = snap_pt(c + vec2(-2.5, -4.5));
                let back_tr = snap_pt(c + vec2(4.5, -4.5));
                let back_br = snap_pt(c + vec2(4.5, 2.5));
                painter.line_segment([back_tl, back_tr], stroke);
                painter.line_segment([back_tr, back_br], stroke);
            } else {
                let sq = Rect::from_min_max(
                    snap_pt(c + vec2(-4.5, -4.5)),
                    snap_pt(c + vec2(4.5, 4.5)),
                );
                painter.rect_stroke(sq, CornerRadius::same(2), stroke, StrokeKind::Middle);
            }
        }
        _ => {
            painter.line_segment(
                [snap_pt(c + vec2(-4.5, -4.5)), snap_pt(c + vec2(4.5, 4.5))],
                stroke,
            );
            painter.line_segment(
                [snap_pt(c + vec2(4.5, -4.5)), snap_pt(c + vec2(-4.5, 4.5))],
                stroke,
            );
        }
    }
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

/// Top-left `Side::Start` notch width (`3 + 30 + 8`), mirroring the top-right window notch.
pub(crate) const START_NOTCH_W: f32 = NOTCH_PAD_EDGE + NOTCH_BTN_W + NOTCH_PAD_IN;

/// Paints the top-left notch flush at `origin` (`se = 14` + concave right flare) and returns its body.
pub(crate) fn paint_start_notch(painter: &egui::Painter, origin: Pos2, aa_px: f32) -> Rect {
    const SEGMENTS: usize = 12;
    let body = Rect::from_min_size(origin, vec2(START_NOTCH_W, NOTCH_H));
    let fill = NOTCH_FILL;
    let center = pos2(body.right() + NOTCH_FLARE, body.top() + NOTCH_FLARE);
    let aa = aa_px.max(0.75);

    let mut mesh = Mesh::default();
    mesh.colored_vertex(body.right_top(), fill);
    for i in 0..=SEGMENTS {
        let theta = -std::f32::consts::FRAC_PI_2 * (1.0 + i as f32 / SEGMENTS as f32);
        let radial = vec2(theta.cos(), theta.sin());
        let inner = center + radial * NOTCH_FLARE;
        mesh.colored_vertex(inner, fill);
        mesh.colored_vertex(inner - radial * aa, Color32::TRANSPARENT);
    }
    for i in 0..SEGMENTS {
        let c = 1 + (i * 2) as u32;
        mesh.add_triangle(0, c, c + 2);
        mesh.add_triangle(c, c + 1, c + 3);
        mesh.add_triangle(c, c + 3, c + 2);
    }
    painter.add(mesh);
    painter.rect_filled(
        body,
        CornerRadius {
            se: NOTCH_CURVE,
            ..Default::default()
        },
        fill,
    );
    body
}

pub(crate) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

pub(crate) fn handle_drag_response(resp: &egui::Response, actions: &mut WindowActions) {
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
                .fill(sidebar_fill(theme))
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
                    match theme.classic.nav_indicator {
                        NavIndicatorStyle::Pill => {
                            ui.painter().rect_filled(
                                row_rect,
                                CornerRadius::same(21),
                                theme.secondary_container,
                            );
                        }
                        NavIndicatorStyle::LeftBar => {
                            ui.painter().rect_filled(
                                row_rect,
                                CornerRadius::same(8),
                                theme.secondary_container,
                            );
                            let bar = Rect::from_center_size(
                                pos2(row_rect.left() + 2.5, row_rect.center().y),
                                vec2(3.0, 18.0),
                            );
                            ui.painter().rect_filled(bar, CornerRadius::same(2), theme.primary);
                        }
                    }
                } else if resp.hovered() {
                    let r = match theme.classic.nav_indicator {
                        NavIndicatorStyle::Pill => 21,
                        NavIndicatorStyle::LeftBar => 8,
                    };
                    ui.painter().rect_filled(
                        row_rect,
                        CornerRadius::same(r),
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
                    let font = if is_active {
                        medium(14.0)
                    } else {
                        regular(14.0)
                    };
                    ui.painter().text(
                        pos2(row_rect.left() + 44.0, row_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        font,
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
        NavDestination::Artist => {
            painter.circle_stroke(c + vec2(0.0, -2.5), 3.2, stroke);
            painter.line_segment([c + vec2(-5.5, 5.5), c + vec2(5.5, 5.5)], stroke);
        }
    }
}

/// Computes the `[0.0, 1.0]` opacity factor for the top scroll fade band from the active
/// tab's vertical scroll offset (`0.0` at rest so headers stay 100% uncropped).
pub fn top_fade_alpha(page_scrolled: f32) -> f32 {
    (page_scrolled / 40.0).clamp(0.0, 1.0)
}

/// Builds a vertical top-to-bottom fade gradient mesh so scrolled page content glides
/// smoothly beneath the Search Bar header (`ytm-rs/src/ui/shell.rs` parity).
pub fn top_fade_band_mesh(rect: Rect, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), color);
    mesh.colored_vertex(rect.right_top(), color);
    mesh.colored_vertex(rect.right_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(rect.left_bottom(), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

/// Sidebar fill: `black(0.28)` glass over ambient wash, or solid surface when glass is off.
pub fn sidebar_fill(theme: &BongTheme) -> Color32 {
    if theme.preset == crate::ui::theme::ThemePreset::LinuxRice {
        return theme.panel_fill(theme.surface_container_low);
    }
    if theme.flat_bg {
        return theme.flat_color.unwrap_or(theme.surface_container_low);
    }
    if !theme.glass_on || theme.classic.sidebar == SidebarStyle::Solid {
        return theme.surface_container_low;
    }
    if theme.is_light {
        Color32::from_black_alpha(14)
    } else {
        Color32::from_black_alpha(71)
    }
}

/// `CentralPanel` fill: transparent so the ambient wash / flat background shows through.
pub fn central_fill(theme: &BongTheme) -> Color32 {
    if theme.preset == crate::ui::theme::ThemePreset::LinuxRice {
        theme.central_panel_fill()
    } else {
        Color32::TRANSPARENT
    }
}

/// Scrolled-content fade color under the top bar.
pub fn top_fade_color(theme: &BongTheme) -> Color32 {
    if theme.preset == crate::ui::theme::ThemePreset::LinuxRice {
        theme.central_panel_fill()
    } else if theme.is_light {
        Color32::from_rgba_unmultiplied(theme.surface.r(), theme.surface.g(), theme.surface.b(), 220)
    } else if theme.flat_bg {
        let base = theme.flat_color.unwrap_or(theme.surface);
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 220)
    } else {
        Color32::from_black_alpha(200)
    }
}

/// Low-intensity (`<= 0.14` alpha) full-window cover-accent wash.
pub fn ambient_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
    let c = |a| Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), c(35));
    mesh.colored_vertex(rect.right_top(), c(20));
    mesh.colored_vertex(rect.right_bottom(), c(6));
    mesh.colored_vertex(rect.left_bottom(), c(14));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

fn paint_radial_drift_lobe(
    painter: &egui::Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    color: Color32,
) {
    const SEGS: usize = 16;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..=SEGS {
        let a = (i as f32 / SEGS as f32) * std::f32::consts::TAU;
        mesh.colored_vertex(
            pos2(center.x + a.cos() * rx, center.y + a.sin() * ry),
            Color32::TRANSPARENT,
        );
    }
    for i in 0..SEGS {
        mesh.add_triangle(0, 1 + i as u32, 2 + i as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paints either the flat background color or the cover-accent ambient wash + optional
/// pure-`egui::Mesh` Mesh Drift lobes on `Order::Background`.
pub fn paint_ambient_backdrop_ex(
    ctx: &egui::Context,
    theme: &BongTheme,
    cover_accent: Option<Color32>,
    drift_phase: f32,
) {
    let screen = ctx.screen_rect();
    if screen.width() <= 1.0 || screen.height() <= 1.0 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::background());
    if theme.flat_bg {
        painter.rect_filled(
            screen,
            CornerRadius::ZERO,
            theme.flat_color.unwrap_or(theme.surface),
        );
        return;
    }
    if !theme.classic.ambient_cover_sync {
        return;
    }
    let Some(raw_accent) = cover_accent else {
        return;
    };
    let wash = attenuate_wash_color(raw_accent, theme.dim_bright, theme.bg_brightness, theme.is_light);
    painter.add(egui::Shape::mesh(ambient_wash_mesh(screen, wash)));

    if theme.anim_bg && theme.bg_speed > 0.0 {
        let (hue, chroma, tone) = rgb_to_hct(wash.r(), wash.g(), wash.b());
        let lobe_chroma = chroma.clamp(24.0, 66.0);
        let lobe_tone = if theme.is_light {
            tone.clamp(55.0, 74.0)
        } else {
            tone.clamp(42.0, 68.0)
        };
        let peak_alpha = if theme.is_light { 20 } else { 26 };
        let lobes = [
            (0.28_f32, 0.30_f32, 0.0_f32, 0.0_f32, 0.42_f32),
            (0.74_f32, 0.26_f32, 2.1_f32, 26.0_f32, 0.38_f32),
            (0.54_f32, 0.72_f32, 4.2_f32, -28.0_f32, 0.44_f32),
        ];
        for (bx, by, offset, hue_shift, radius_frac) in lobes {
            let cx = screen.left() + screen.width() * (bx + 0.09 * (drift_phase + offset).sin());
            let cy = screen.top()
                + screen.height() * (by + 0.08 * (drift_phase * 0.78 + offset * 1.3).cos());
            let c = hct_tone_color(hue + hue_shift, lobe_chroma, lobe_tone);
            let lobe_col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), peak_alpha);
            paint_radial_drift_lobe(
                &painter,
                pos2(cx, cy),
                screen.width() * radius_frac,
                screen.height() * radius_frac,
                lobe_col,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn ambient_fills_are_translucent_and_subtle() {
        let t = BongTheme::from_preset(ThemePreset::BongWarm);
        assert_eq!(sidebar_fill(&t), Color32::from_black_alpha(71));
        assert_eq!(central_fill(&t), Color32::TRANSPARENT);
        let m = ambient_wash_mesh(Rect::from_min_size(Pos2::ZERO, vec2(10.0, 10.0)), Color32::RED);
        assert!(m.vertices.iter().all(|v| v.color.a() as f32 / 255.0 <= 0.14));
    }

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
        assert!(
            !NAV_RAIL_ITEMS
                .iter()
                .any(|(dest, _)| *dest == NavDestination::Artist)
        );
    }

    #[test]
    fn notch_uses_black_42_alpha_cutout_fill_and_centers_search_at_1920px() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let mut theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.centered_search_bar = true;
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let mut search_state = SearchBarState::default();
        let mut rail_expanded = true;
        let mut mascot_slots = MascotSlots::default();
        let mut actions = WindowActions::default();

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let (_, _, _, hamburger_animating) = render_top_bar(
                    ctx,
                    &theme,
                    &mut rail_expanded,
                    &mut search_state,
                    false,
                    true,
                    &mut mascot_slots,
                    &mut actions,
                );
                assert!(!hamburger_animating);
            },
        );

        let notch_shape = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.corner_radius.sw == NOTCH_CURVE => Some(r),
                _ => None,
            })
            .expect("top-right notch rect must be emitted");
        assert_eq!(notch_shape.fill, Color32::from_black_alpha(107));
        assert!((notch_shape.rect.height() - NOTCH_H).abs() < 1.0);
        assert!((notch_shape.rect.right() - 1920.0).abs() < 1.0);

        let pill_rect = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(theme.classic.search_radius) =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("search pill must be emitted");
        assert!(
            (pill_rect.center().x - screen.center().x).abs() <= 1.0,
            "search bar must be centered on 1920px window midline (960.0), got {}",
            pill_rect.center().x
        );
        assert!(
            (pill_rect.width() - SEARCH_PILL_MAX_WIDTH).abs() <= 0.5,
            "expected max width 520px at 1920px, got {}",
            pill_rect.width()
        );
    }

    #[test]
    fn classic_titlebar_and_left_aligned_search_toggle_cleanly() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let mut theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.classic_titlebar = true;
        theme.centered_search_bar = false;
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let mut search_state = SearchBarState::default();
        let mut rail_expanded = true;
        let mut mascot_slots = MascotSlots::default();
        let mut actions = WindowActions::default();

        let classic_rects = classic_titlebar_button_rects(screen);
        assert_eq!(classic_rects.len(), 3);
        for r in classic_rects {
            assert!((r.width() - CLASSIC_BTN_W).abs() < 0.01);
            assert!((r.height() - TOP_BAR_HEIGHT).abs() < 0.01);
        }
        assert!((classic_rects[2].right() - screen.right()).abs() < 0.01);

        let out = ctx.run(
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

        let has_notch = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => r.corner_radius.sw == NOTCH_CURVE,
            _ => false,
        });
        assert!(!has_notch, "classic_titlebar must hide curved notch");

        let pill_rect = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(theme.classic.search_radius) =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("search pill must be emitted");
        assert!(
            pill_rect.center().x < screen.center().x - 100.0,
            "default left-aligned search bar must sit left of midline, got {}",
            pill_rect.center().x
        );
    }

    #[test]
    fn top_fade_band_fades_opaque_to_transparent() {
        assert_eq!(top_fade_alpha(0.0), 0.0);
        assert_eq!(top_fade_alpha(-5.0), 0.0);
        assert!((top_fade_alpha(20.0) - 0.5).abs() < 1e-5);
        assert_eq!(top_fade_alpha(40.0), 1.0);
        assert_eq!(top_fade_alpha(120.0), 1.0);

        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, TOP_FADE_BAND_H));
        let mesh = top_fade_band_mesh(rect, Color32::from_rgb(0x12, 0x10, 0x0E));
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.vertices[0].color.a(), 255);
        assert_eq!(mesh.vertices[1].color.a(), 255);
        assert_eq!(mesh.vertices[2].color.a(), 0);
        assert_eq!(mesh.vertices[3].color.a(), 0);
    }
}
