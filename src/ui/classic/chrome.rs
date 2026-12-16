use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Order, Pos2, Rect,
    Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2,
};
use winit::window::ResizeDirection;

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::backdrop::{
    BackdropFrame, CoverBackdrop, KAWARP_DEFAULT_DITHER, KawarpUniforms, kawarp_beat_pulse,
    paint_kawarp_frame,
};
use crate::ui::classic::icons;
use crate::ui::classic::preset::{
    NavStyle, PageBg, SidebarStyle, paint_frosted_glass, paint_frosted_glass_ex,
};
use crate::ui::classic::search_bar::{
    SEARCH_PILL_MIN_WIDTH, render_search_bar_ex, should_paint_search_glass,
};
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT, ThemePreset, lerp_premul};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::widgets::format_compact_count;
use crate::ui::color::{
    anim_bool_timed, attenuate_wash_color, lerp_color, mix_rgb, unorm_black, unorm_ink, unorm_tint,
    unorm_white,
};
use crate::ui::i18n;
use crate::ui::state::{
    AccountUiState, MascotSlots, NavDestination, SearchBarAction, SearchBarState, ViewsActions,
    WindowActions,
};
use crate::ui::window_frame::handle_drag_response;

pub const TOP_BAR_HEIGHT: f32 = 58.0;
pub const TOP_FADE_BAND_H: f32 = 18.0;
pub const CLASSIC_BTN_W: f32 = 46.0;
pub const CLASSIC_BTN_H: f32 = 32.0;
pub const RAIL_COLLAPSED_W: f32 = 64.0;
pub const RAIL_EXPANDED_W: f32 = 200.0;
const NAV_ITEM_H: f32 = 40.0;
pub const NOTCH_H: f32 = 32.0;
const NOTCH_BTN_W: f32 = 30.0;
const NOTCH_BTN_H: f32 = 24.0;
const NOTCH_TOP: f32 = 3.0;
const NOTCH_GAP: f32 = 2.0;
const NOTCH_PAD_EDGE: f32 = 3.0;
const NOTCH_PAD_IN: f32 = 8.0;
pub(crate) const NOTCH_FLARE: f32 = 8.0;
const NOTCH_SEP: f32 = 7.0;
/// Id of the window-controls notch `Area`; page items are its sublayer.
pub(crate) const NOTCH_AREA_ID: &str = "bong_window_control_notch";
pub(crate) const NOTCH_BUTTON_SIZE: egui::Vec2 = vec2(NOTCH_BTN_W, NOTCH_BTN_H);

/// Vertical centre of the notch's buttons and items.
pub(crate) fn notch_items_center_y(screen: Rect) -> f32 {
    screen.top() + NOTCH_TOP + NOTCH_BTN_H * 0.5
}
/// Fixed width of the left action slot in the top-right notch (`Avatar` in shell, `⋯` in NP).
/// Locked to `NOTCH_AVATAR` (`24px`) so notch width (`136px`) and slot center never shift.
pub(crate) const NOTCH_ACTION_SLOT_W: f32 = NOTCH_AVATAR;
const NOTCH_AVATAR: f32 = 24.0;
const NOTCH_BUTTONS_W: f32 = NOTCH_BTN_W * 3.0 + NOTCH_GAP * 2.0;
/// Main-shell notch: `[avatar | - [] x]`; Now Playing expands it on hover when settled.
const NOTCH_W: f32 =
    NOTCH_PAD_EDGE + NOTCH_BUTTONS_W + NOTCH_SEP + NOTCH_ACTION_SLOT_W + NOTCH_PAD_IN;
pub const NOTCH_TOTAL_W: f32 = NOTCH_W + NOTCH_FLARE;

/// Fixed `24x24` slot rect shared by shell `Avatar` and Now Playing `⋯` inside the notch.
pub(crate) fn notch_action_slot_rect(screen: Rect) -> Rect {
    let right = notch_items_right(screen);
    let cy = notch_items_center_y(screen);
    Rect::from_center_size(
        pos2(right - NOTCH_ACTION_SLOT_W * 0.5, cy),
        vec2(NOTCH_ACTION_SLOT_W, NOTCH_AVATAR),
    )
}

/// Notch width for `items_w` of page items beside `- [] x` (none: just the buttons).
pub(crate) fn notch_width(items_w: f32) -> f32 {
    let items = if items_w > 0.0 { NOTCH_SEP + items_w } else { 0.0 };
    NOTCH_PAD_EDGE + NOTCH_BUTTONS_W + items + NOTCH_PAD_IN
}

/// Notch body hanging from the window's top-right, its left edge on whole pixels.
pub(crate) fn notch_body_rect(screen: Rect, items_w: f32, px: f32) -> Rect {
    let snap = |v: f32| (v / px).round() * px;
    Rect::from_min_max(
        pos2(snap(screen.right() - notch_width(items_w)), screen.top()),
        pos2(screen.right(), snap(screen.top() + NOTCH_H)),
    )
}

/// Strict-UNORM notch fill: darker than the page, lighter on light themes.
pub(crate) fn notch_fill(is_light: bool) -> Color32 {
    if is_light { unorm_white(0.55) } else { unorm_black(0.42) }
}

/// Right edge of the notch's items area (left of the divider).
/// Notch fill honoring the Light -> Dark Now Playing blend carried by `theme.chrome_t`.
pub(crate) fn notch_fill_blend(theme: &BongTheme) -> Color32 {
    if theme.chrome_t > 0.0 {
        lerp_premul(notch_fill(true), notch_fill(false), theme.chrome_t)
    } else {
        notch_fill(theme.is_light)
    }
}

pub(crate) fn notch_items_right(screen: Rect) -> f32 {
    screen.right() - NOTCH_PAD_EDGE - NOTCH_BUTTONS_W - NOTCH_SEP
}

fn notch_items_id() -> egui::Id {
    egui::Id::new("bong_notch_items_w")
}

/// A page (Now Playing) puts `w` points of its own items in the notch this pass,
/// replacing the avatar slot; call before `render_window_controls`.
pub(crate) fn set_notch_items_w(ctx: &egui::Context, w: f32) {
    ctx.data_mut(|d| d.insert_temp(notch_items_id(), w));
}

/// Top of a right-edge scrollbar so it never runs under the window-controls notch.
pub(crate) fn scrollbar_clear_top(area_top: f32, screen_top: f32) -> f32 {
    area_top.max(screen_top + NOTCH_H + 2.0)
}
const NOTCH_CURVE: u8 = 14;
pub(crate) const NOTCH_BUTTON_RADIUS: u8 = 7;
const WINDOW_CORNER_RADIUS: u8 = 8;

pub const NAV_MAIN_ITEMS: [(NavDestination, &str); 4] = [
    (NavDestination::Home, "Trang chủ"),
    (NavDestination::Explore, "Khám phá"),
    (NavDestination::Feed, "Bảng tin"),
    (NavDestination::Library, "Thư viện"),
];

pub fn search_box_layout_aligned(
    screen: Rect,
    left_edge: f32,
    right_edge: f32,
    centered: bool,
    max_px: f32,
) -> (f32, f32) {
    let avail = (right_edge - left_edge).max(160.0);
    let cap = max_px.max(SEARCH_PILL_MIN_WIDTH);
    let width = (screen.width() * 0.44)
        .clamp(SEARCH_PILL_MIN_WIDTH.min(avail), cap)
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

pub fn classic_titlebar_button_rects(screen: Rect) -> [Rect; 3] {
    let total_w = CLASSIC_BTN_W * 3.0;
    let start_x = screen.right() - total_w;
    [
        Rect::from_min_size(pos2(start_x, screen.top()), vec2(CLASSIC_BTN_W, CLASSIC_BTN_H)),
        Rect::from_min_size(
            pos2(start_x + CLASSIC_BTN_W, screen.top()),
            vec2(CLASSIC_BTN_W, CLASSIC_BTN_H),
        ),
        Rect::from_min_size(
            pos2(start_x + CLASSIC_BTN_W * 2.0, screen.top()),
            vec2(CLASSIC_BTN_W, CLASSIC_BTN_H),
        ),
    ]
}

pub fn titlebar_buttons_rect(screen: Rect, classic_titlebar: bool) -> Rect {
    if classic_titlebar {
        let rects = classic_titlebar_button_rects(screen);
        rects[0].union(rects[2])
    } else {
        Rect::from_min_max(
            pos2(screen.right() - NOTCH_W - NOTCH_FLARE, screen.top()),
            pos2(screen.right(), screen.top() + NOTCH_H),
        )
    }
}

pub fn titlebar_right_gap(screen: Rect, classic_titlebar: bool) -> f32 {
    let extra = if classic_titlebar { 28.0 } else { 0.0 };
    (screen.right() - titlebar_buttons_rect(screen, classic_titlebar).left()) + 12.0 + extra
}

const RELOAD_BTN_SIZE: f32 = 34.0;

fn render_reload_button(ui: &mut egui::Ui, theme: &BongTheme, hover_pill: Color32) -> bool {
    icons::icon_only_button(
        ui,
        vec2(RELOAD_BTN_SIZE, RELOAD_BTN_SIZE),
        CornerRadius::same(17),
        Color32::TRANSPARENT,
        hover_pill,
        Some(theme.tr("Tải lại trang", "Reload page")),
        |p, c, hov| {
            let fg = if hov {
                theme.on_surface
            } else {
                theme.on_surface_variant
            };
            icons::paint_reload_icon(p, c, 19.0, fg);
        },
    )
    .clicked()
}

pub(crate) const TOP_BAR_GLASS_SCROLL_THRESHOLD: f32 = 0.5;

pub(crate) fn should_paint_top_bar_glass(theme: &BongTheme, scroll_y: f32) -> bool {
    theme.glass_on
        && !theme.is_light
        && !theme.classic.top_bar_solid
        && theme.classic.top_bar_glass.is_some()
        && scroll_y.is_finite()
        && scroll_y > TOP_BAR_GLASS_SCROLL_THRESHOLD
}

pub(crate) fn top_bar_frost_layout(
    header_rect: Rect,
    search_h: f32,
    page_scrolled: f32,
) -> (Rect, f32, f32) {
    let h = search_h.max(42.0);
    let frosted = Rect::from_min_max(
        header_rect.left_top(),
        pos2(
            header_rect.right(),
            (header_rect.top() + h + 6.0).min(header_rect.bottom()),
        ),
    );
    let fade = (h * 0.8).round();
    let scrolled = if !page_scrolled.is_finite() || page_scrolled <= TOP_BAR_GLASS_SCROLL_THRESHOLD {
        0.0
    } else {
        (page_scrolled / 40.0).clamp(0.0, 1.0)
    };
    (frosted, fade, scrolled)
}

fn append_vgradient_rows(
    mesh: &mut Mesh,
    rect: Rect,
    top_col: Color32,
    bot_col: Color32,
    has_prev_row: bool,
) {
    const STEPS: usize = 8;
    let lerp_premul = |a: Color32, b: Color32, t: f32| {
        let inv = 1.0 - t;
        Color32::from_rgba_premultiplied(
            (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
            (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
            (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
            (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8,
        )
    };
    let start_idx = mesh.vertices.len() as u32;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let s = t * t * (3.0 - 2.0 * t);
        let y = rect.top() + rect.height() * t;
        let c = lerp_premul(top_col, bot_col, s);
        mesh.colored_vertex(pos2(rect.left(), y), c);
        mesh.colored_vertex(pos2(rect.right(), y), c);
    }
    let pairs = if has_prev_row { STEPS + 1 } else { STEPS };
    let base0 = if has_prev_row {
        start_idx - 2
    } else {
        start_idx
    };
    for i in 0..pairs as u32 {
        let b = base0 + i * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
}

fn fade_out_down(painter: &egui::Painter, rect: Rect, fade: f32, color: Color32) {
    if color.a() == 0 {
        return;
    }
    let from = (rect.bottom() - fade).max(rect.top());
    // Emit one contiguous mesh (solid top band + smoothstep fade sharing the `from` row)
    // so egui's RectShape AA feathering never creates a double-blended seam at `from` or `rect.top()`.
    let mut mesh = Mesh::default();
    let has_solid = from > rect.top();
    if has_solid {
        mesh.colored_vertex(pos2(rect.left(), rect.top()), color);
        mesh.colored_vertex(pos2(rect.right(), rect.top()), color);
    }
    append_vgradient_rows(
        &mut mesh,
        rect.with_min_y(from),
        color,
        Color32::TRANSPARENT,
        has_solid,
    );
    painter.add(egui::Shape::mesh(mesh));
}

#[allow(clippy::too_many_arguments)]
pub fn render_floating_search_header(
    ctx: &egui::Context,
    theme: &BongTheme,
    content_rect: Rect,
    search_state: &mut SearchBarState,
    is_searching: bool,
    page_scrolled: f32,
    actions: &mut WindowActions,
) -> (SearchBarAction, bool, Option<Duration>) {
    let mut search_action = SearchBarAction::None;
    let mut reload_clicked = false;
    let mut debounce_repaint: Option<Duration> = None;
    let page_scrolled = if !page_scrolled.is_finite() || page_scrolled <= TOP_BAR_GLASS_SCROLL_THRESHOLD {
        0.0
    } else {
        page_scrolled
    };

    let screen = ctx.screen_rect();
    let px = 1.0 / ctx.pixels_per_point().max(1.0);
    let snap_scalar = |v: f32| (v / px).round() * px;
    let right_gap = titlebar_right_gap(screen, theme.classic_titlebar);

    let header_left = content_rect.left().max(screen.left());
    let header_right = content_rect.right().max(header_left + 1.0);
    // Keep floating search header's interactive Area & drag strips clear of the right vertical scrollbar lane.
    let scrollbar_lane_w = theme.classic.scrollbar_width + 8.0;
    let interact_right = (header_right - scrollbar_lane_w).max(header_left + 1.0);
    let has_capsule = theme.classic.search_capsule.is_some();
    let header_h = if has_capsule { 64.0 } else { TOP_BAR_HEIGHT };
    let header_rect = Rect::from_min_max(
        pos2(header_left, screen.top()),
        pos2(header_right, screen.top() + header_h),
    );
    let header_hit_rect = Rect::from_min_max(
        header_rect.min,
        pos2(interact_right, header_rect.bottom()),
    );
    let controls_clearance_right =
        (content_rect.right() - scrollbar_lane_w).min(screen.right() - right_gap);
    let left_edge = (header_left + 24.0).min(controls_clearance_right.max(header_left));
    let right_edge = controls_clearance_right.max(left_edge);

    let header_layer = egui::LayerId::new(
        Order::Background,
        egui::Id::new("bong_floating_search_header"),
    );
    ctx.set_sublayer(egui::LayerId::background(), header_layer);
    egui::Area::new(header_layer.id)
        .order(Order::Background)
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .fixed_pos(header_rect.min)
        .default_size(header_hit_rect.size())
        .show(ctx, |ui| {
            ui.set_clip_rect(header_rect);
            let _ = ui.allocate_exact_size(header_hit_rect.size(), Sense::empty());
            let hover_pill = unorm_ink(theme.is_light, 0.09);

            if let Some([cap_alpha, cap_radius]) = theme.classic.search_capsule {
                let avail = (right_edge - left_edge).max(200.0);
                let pad_l = 10.0_f32;
                let reload_w = 34.0_f32;
                let gap = 6.0_f32;
                let pad_r = 10.0_f32;
                let chrome_w = pad_l + reload_w + gap + pad_r;
                let search_max = theme.classic.search_max_px.max(SEARCH_PILL_MIN_WIDTH);
                let max_search_avail = (avail - chrome_w).max(160.0);
                let desired_search_w = (screen.width() * 0.48)
                    .clamp(SEARCH_PILL_MIN_WIDTH.min(max_search_avail), search_max)
                    .min(max_search_avail);
                let max_cap = if theme.classic.search_capsule_px > 0.0 {
                    avail.min(theme.classic.search_capsule_px)
                } else {
                    avail
                };
                let cap_w = (chrome_w + desired_search_w).min(max_cap).max(chrome_w + 120.0);
                let search_w = (cap_w - chrome_w).max(120.0);
                let cap_x = if theme.centered_search_bar {
                    let ideal_x = screen.center().x - cap_w * 0.5;
                    ideal_x.clamp(left_edge, (right_edge - cap_w).max(left_edge))
                } else {
                    left_edge
                };
                let cap_rect = Rect::from_min_size(pos2(cap_x, screen.top() + 8.0), vec2(cap_w, 54.0));

                if cap_rect.top() > header_rect.top() + 1.0 {
                    let drag_above = Rect::from_min_max(
                        pos2(header_left, header_rect.top()),
                        pos2(right_edge, cap_rect.top()),
                    );
                    let resp_above = ui.interact(
                        drag_above,
                        ui.make_persistent_id("bong_top_bar_drag_over_search"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&resp_above, actions);
                }
                if cap_rect.left() > header_left + 4.0 {
                    let drag_left_rect = Rect::from_min_max(
                        pos2(header_left, cap_rect.top()),
                        pos2(cap_rect.left() - 4.0, header_rect.bottom()),
                    );
                    let drag_left = ui.interact(
                        drag_left_rect,
                        ui.make_persistent_id("bong_top_bar_drag_left"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_left, actions);
                }

                if should_paint_top_bar_glass(theme, page_scrolled) {
                    if let Some(glass) = theme.classic.top_bar_glass {
                        let scrolled = (page_scrolled / 40.0).clamp(0.0, 1.0);
                        paint_frosted_glass(ui.painter(), cap_rect, cap_radius, glass, scrolled);
                    }
                }
                let cap_r = CornerRadius::same(cap_radius.round().clamp(0.0, 255.0) as u8);
                if theme.is_light {
                    ui.painter().add(
                        egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: unorm_black(0.10),
                        }
                        .as_shape(cap_rect, cap_r),
                    );
                }
                let cap_fill = if theme.is_light {
                    unorm_white(cap_alpha)
                } else {
                    unorm_black(cap_alpha)
                };
                ui.painter().rect(
                    cap_rect,
                    cap_r,
                    cap_fill,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)),
                    StrokeKind::Inside,
                );

                let inner_rect = Rect::from_min_max(
                    pos2(cap_rect.left() + pad_l, cap_rect.top()),
                    pos2((cap_rect.right() - pad_r).max(cap_rect.left() + pad_l), cap_rect.bottom()),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if render_reload_button(ui, theme, hover_pill) {
                            reload_clicked = true;
                        }
                        let (act, deb) = render_search_bar_ex(
                            ui,
                            ctx,
                            theme,
                            search_state,
                            is_searching,
                            search_w,
                            should_paint_search_glass(theme, page_scrolled, false),
                        );
                        search_action = act;
                        debounce_repaint = deb;
                    },
                );

                if right_edge > cap_rect.right() + 4.0 {
                    let drag_right_rect = Rect::from_min_max(
                        pos2(cap_rect.right() + 4.0, header_rect.top()),
                        pos2(right_edge, header_rect.bottom()),
                    );
                    let drag_right = ui.interact(
                        drag_right_rect,
                        ui.make_persistent_id("bong_top_bar_drag_right"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_right, actions);
                }
            } else {
                let mut top_bar_frosted = false;
                if theme.classic.top_bar_solid {
                    let solid_fill = if theme.flat_bg {
                        theme.flat_color.unwrap_or(theme.surface)
                    } else {
                        theme.surface
                    };
                    ui.painter()
                        .rect_filled(header_rect, CornerRadius::ZERO, solid_fill);
                } else if theme.classic.top_bar_band.is_none() {
                    if let Some(glass) = theme.classic.top_bar_glass {
                        let (frosted, fade, scrolled) = top_bar_frost_layout(
                            header_rect,
                            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
                            page_scrolled,
                        );
                        if scrolled > 0.001 {
                            if should_paint_top_bar_glass(theme, page_scrolled) {
                                paint_frosted_glass_ex(
                                    ui.painter(),
                                    frosted,
                                    0.0,
                                    glass,
                                    scrolled,
                                    true,
                                    fade,
                                    0.0,
                                );
                                top_bar_frosted = true;
                            }
                            let shade = if theme.is_light {
                                unorm_white(0.94 * scrolled)
                            } else {
                                unorm_black(0.55 * scrolled)
                            };
                            fade_out_down(ui.painter(), frosted, fade, shade);
                        }
                    }
                }

                let reload_w = 34.0_f32;
                let reload_gap = 8.0_f32;
                let reload_span = reload_w + reload_gap;
                let (search_x, search_w) = search_box_layout_aligned(
                    screen,
                    left_edge + reload_span,
                    right_edge,
                    theme.centered_search_bar,
                    theme.classic.search_max_px,
                );
                let reload_x = (search_x - reload_span).max(left_edge);

                if reload_x > header_left + 4.0 {
                    let drag_left_rect = Rect::from_min_max(
                        pos2(header_left, header_rect.top()),
                        pos2(reload_x - 4.0, header_rect.bottom()),
                    );
                    let drag_left = ui.interact(
                        drag_left_rect,
                        ui.make_persistent_id("bong_top_bar_drag_left"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_left, actions);
                }

                let reload_rect = Rect::from_min_size(
                    pos2(reload_x, header_rect.top()),
                    vec2(reload_w, TOP_BAR_HEIGHT),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(reload_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        if render_reload_button(ui, theme, hover_pill) {
                            reload_clicked = true;
                        }
                    },
                );

                let search_rect = Rect::from_min_size(
                    pos2(search_x, header_rect.top()),
                    vec2(search_w, TOP_BAR_HEIGHT),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(search_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let (act, deb) = render_search_bar_ex(
                            ui,
                            ctx,
                            theme,
                            search_state,
                            is_searching,
                            search_w,
                            should_paint_search_glass(theme, page_scrolled, top_bar_frosted),
                        );
                        search_action = act;
                        debounce_repaint = deb;
                    },
                );

                let search_right = search_x + search_w;
                if right_edge > search_right + 4.0 {
                    let drag_right_rect = Rect::from_min_max(
                        pos2(search_right + 4.0, header_rect.top()),
                        pos2(right_edge, header_rect.bottom()),
                    );
                    let drag_right = ui.interact(
                        drag_right_rect,
                        ui.make_persistent_id("bong_top_bar_drag_right"),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_right, actions);
                }
            }

            if !theme.classic_titlebar {
                let notch_bottom = snap_scalar(screen.top() + NOTCH_H);
                let under_left = right_edge.min(interact_right);
                if header_rect.bottom() > notch_bottom + 1.0 && interact_right > under_left + 1.0
                {
                    let under_notch = Rect::from_min_max(
                        pos2(under_left, notch_bottom),
                        pos2(interact_right, header_rect.bottom()),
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

    (search_action, reload_clicked, debounce_repaint)
}

#[cfg(test)]
pub fn render_window_controls(
    ctx: &egui::Context,
    theme: &BongTheme,
    window_maximized: bool,
    avatar_alpha: f32,
    actions: &mut WindowActions,
) {
    let mut account = AccountUiState::default();
    let mut view_actions = ViewsActions::default();
    render_window_controls_core(
        ctx,
        theme,
        window_maximized,
        avatar_alpha,
        &mut account,
        None,
        actions,
        &mut view_actions,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_window_controls_with_account(
    ctx: &egui::Context,
    theme: &BongTheme,
    window_maximized: bool,
    avatar_alpha: f32,
    account: &mut AccountUiState,
    artwork: &mut ArtworkCache,
    actions: &mut WindowActions,
    view_actions: &mut ViewsActions,
) {
    render_window_controls_core(
        ctx,
        theme,
        window_maximized,
        avatar_alpha,
        account,
        Some(artwork),
        actions,
        view_actions,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_window_controls_core(
    ctx: &egui::Context,
    theme: &BongTheme,
    window_maximized: bool,
    avatar_alpha: f32,
    account: &mut AccountUiState,
    mut artwork: Option<&mut ArtworkCache>,
    actions: &mut WindowActions,
    view_actions: &mut ViewsActions,
) {
    let avatar_alpha = avatar_alpha.clamp(0.0, 1.0);
    let screen = ctx.screen_rect();
    let px = 1.0 / ctx.pixels_per_point().max(1.0);
    let snap_scalar = |v: f32| (v / px).round() * px;
    let snap_pt = |p: Pos2| {
        pos2(
            (p.x / px).round() * px + px * 0.5,
            (p.y / px).round() * px + px * 0.5,
        )
    };
    let page_items = ctx.data_mut(|d| d.remove_temp::<f32>(notch_items_id()));
    let items_w = page_items.unwrap_or(NOTCH_ACTION_SLOT_W);
    let notch_body = notch_body_rect(screen, items_w, px);
    let classic_rects = classic_titlebar_button_rects(screen);
    let mut avatar_anchor: Option<Rect> = None;

    if theme.classic_titlebar {
        avatar_anchor = render_classic_window_buttons(
            ctx,
            theme,
            screen,
            classic_rects,
            window_maximized,
            avatar_alpha,
            account,
            artwork.as_deref_mut(),
            snap_pt,
            actions,
        );
    } else {
        let notch_area_left = (notch_body.left() - NOTCH_FLARE - 2.0).max(screen.left());
        let notch_area_rect = Rect::from_min_max(
            pos2(notch_area_left, screen.top()),
            pos2(screen.right(), notch_body.bottom()),
        );
        egui::Area::new(egui::Id::new(NOTCH_AREA_ID))
            .order(Order::Foreground)
            .movable(false)
            .constrain(false)
            .fade_in(false)
            .default_size(notch_area_rect.size())
            .fixed_pos(notch_area_rect.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(notch_area_rect);
                let _ = ui.allocate_exact_size(notch_area_rect.size(), Sense::empty());
                // Painted on the Area's own layer so page items (a sublayer) sit above it.
                let notch_gfx_painter = ui.painter().clone();

                let notch_fill = notch_fill_blend(theme);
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

                let divider_x = snap_scalar(notch_items_right(screen)) + NOTCH_SEP * 0.5;
                let mid_y = screen.top() + NOTCH_TOP + NOTCH_BTN_H * 0.5;
                notch_gfx_painter.vline(
                    divider_x,
                    mid_y - 7.0..=mid_y + 7.0,
                    Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.18)),
                );
                if avatar_alpha > 0.0 && page_items.is_none() {
                    let slot_rect = notch_action_slot_rect(screen);
                    paint_avatar_slot(
                        ui,
                        &notch_gfx_painter,
                        theme,
                        slot_rect,
                        avatar_alpha,
                        account,
                        artwork.as_deref_mut(),
                    );
                    avatar_anchor = Some(slot_rect);
                }

                let buttons_left = notch_body.right() - NOTCH_PAD_EDGE - NOTCH_BUTTONS_W;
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

                    let h = anim_bool_timed(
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
                            let alpha = if theme.is_light {
                                if down { 0.14 } else { 0.08 }
                            } else if down {
                                0.17
                            } else {
                                0.10
                            };
                            unorm_ink(theme.is_light, alpha * h)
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

    if avatar_alpha <= 0.02 {
        account.popover_open = false;
        account.manual_token_open = false;
        account.manual_token_input.clear();
    } else if account.popover_open {
        let anchor = avatar_anchor.unwrap_or_else(|| notch_action_slot_rect(screen));
        render_account_popover(ctx, theme, anchor, account, artwork, view_actions);
    }
}

/// Top-bar account slot (`24x24` disc centered inside `slot_rect`).
fn paint_avatar_slot(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    theme: &BongTheme,
    rect: Rect,
    alpha: f32,
    account: &mut AccountUiState,
    artwork: Option<&mut ArtworkCache>,
) {
    let id = ui.make_persistent_id("bong_notch_avatar");
    let hover_tip = if let Some(ref prof) = account.profile {
        if prof.permalink.is_empty() {
            prof.display_name().to_string()
        } else {
            format!("{} (@{})", prof.display_name(), prof.permalink)
        }
    } else if account.is_signing_in || account.is_loading_profile {
        theme
            .tr("Đang đăng nhập SoundCloud...", "Signing in to SoundCloud...")
            .to_string()
    } else {
        theme
            .tr("Đăng nhập SoundCloud", "Sign in to SoundCloud")
            .to_string()
    };
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_text(hover_tip);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        account.popover_open = !account.popover_open;
        if !account.popover_open {
            account.manual_token_open = false;
            account.manual_token_input.clear();
        }
        ui.ctx().request_repaint();
    }
    let h = anim_bool_timed(
        ui.ctx(),
        id.with("h"),
        resp.hovered() || account.popover_open,
        theme.scaled_anim_secs(0.12),
    );
    let c = rect.center();
    let radius = NOTCH_AVATAR * 0.5;

    if let Some(ref prof) = account.profile {
        let url = prof
            .avatar_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty() && !u.contains("default_avatar"));
        let tex_id = url.and_then(|u| artwork.and_then(|cache| cache.get_or_request(ui.ctx(), u)));
        if let Some(tid) = tex_id {
            let mut mesh = egui::Mesh::with_texture(tid);
            let steps = 20usize;
            let uv_c = pos2(0.5, 0.5);
            let tint = unorm_white(alpha);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: c,
                uv: uv_c,
                color: tint,
            });
            for i in 0..=steps {
                let ang = (i as f32 / steps as f32) * std::f32::consts::TAU;
                let (s, cs) = ang.sin_cos();
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: pos2(c.x + radius * cs, c.y + radius * s),
                    uv: pos2(0.5 + 0.5 * cs, 0.5 + 0.5 * s),
                    color: tint,
                });
                if i > 0 {
                    mesh.indices.extend_from_slice(&[0, i as u32, (i + 1) as u32]);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        } else {
            let fill = unorm_tint(theme.primary_container, (0.85 + 0.15 * h) * alpha);
            painter.circle_filled(c, radius, fill);
            let initial = prof
                .display_name()
                .chars()
                .next()
                .unwrap_or('B')
                .to_uppercase()
                .to_string();
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                initial,
                theme.semibold(11.5),
                unorm_tint(theme.on_primary_container, alpha),
            );
        }
        if h > 0.02 {
            painter.circle_stroke(
                c,
                radius,
                Stroke::new(1.5_f32, unorm_tint(theme.primary, h * alpha)),
            );
        }
        return;
    }

    painter.circle_filled(
        c,
        radius,
        unorm_ink(theme.is_light, (0.08 + 0.08 * h) * alpha),
    );
    let fg = unorm_tint(mix_rgb(theme.on_surface_variant, theme.on_surface, h), alpha);
    painter.circle_filled(c + vec2(0.0, -3.0), 3.4, fg);
    // Shoulders: a circle clipped inside the avatar disc.
    painter
        .with_clip_rect(Rect::from_center_size(c, vec2(20.0, 20.0)))
        .circle_filled(c + vec2(0.0, 9.0), 6.0, fg);
}

#[allow(clippy::too_many_arguments)]
fn render_classic_window_buttons(
    ctx: &egui::Context,
    theme: &BongTheme,
    screen: Rect,
    rects: [Rect; 3],
    window_maximized: bool,
    avatar_alpha: f32,
    account: &mut AccountUiState,
    artwork: Option<&mut ArtworkCache>,
    snap_pt: impl Fn(Pos2) -> Pos2,
    actions: &mut WindowActions,
) -> Option<Rect> {
    let avatar_slot = Rect::from_center_size(
        pos2(rects[0].left() - 14.0, screen.top() + CLASSIC_BTN_H * 0.5),
        vec2(24.0, NOTCH_AVATAR),
    );
    let left_edge = if avatar_alpha > 0.0 {
        avatar_slot.left() - 2.0
    } else {
        rects[0].left()
    };
    let area_rect = Rect::from_min_max(pos2(left_edge, screen.top()), pos2(screen.right(), rects[2].bottom()));
    let gfx = ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::new("bong_classic_titlebar_gfx"),
    ));
    let mut returned_anchor = None;
    egui::Area::new(egui::Id::new("bong_classic_titlebar_area"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .default_size(area_rect.size())
        .fixed_pos(area_rect.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(area_rect);
            let _ = ui.allocate_exact_size(area_rect.size(), Sense::empty());
            if avatar_alpha > 0.0 {
                paint_avatar_slot(
                    ui,
                    &gfx,
                    theme,
                    avatar_slot,
                    avatar_alpha,
                    account,
                    artwork,
                );
                returned_anchor = Some(avatar_slot);
            }
            for (idx, rect) in rects.into_iter().enumerate() {
                let id = ui.make_persistent_id(("bong_classic_win_ctrl", idx));
                let resp = ui.interact(rect, id, Sense::click());
                let hovered = resp.hovered();
                let down = resp.is_pointer_button_down_on();
                if hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = anim_bool_timed(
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
                    } else {
                        let alpha = if down { 0.13 } else { 0.08 };
                        unorm_ink(theme.is_light, alpha * h)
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
    returned_anchor
}

fn render_account_popover(
    ctx: &egui::Context,
    theme: &BongTheme,
    anchor: Rect,
    account: &mut AccountUiState,
    artwork: Option<&mut ArtworkCache>,
    view_actions: &mut ViewsActions,
) {
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        account.popover_open = false;
        account.manual_token_open = false;
        account.manual_token_input.clear();
        return;
    }
    let screen = ctx.screen_rect();
    let pad = 16_i8;
    let pad_f = f32::from(pad);
    let pop_w = 316.0_f32.min((screen.width() - 24.0).max(240.0));
    let inner_w = (pop_w - pad_f * 2.0 - 2.0).max(180.0);
    let min_x = screen.left() + 12.0;
    let max_x = (screen.right() - pop_w - 12.0).max(min_x);
    let pos_x = (anchor.right() - pop_w).clamp(min_x, max_x);
    let min_y = screen.top() + 36.0;
    let max_y = (screen.bottom() - 180.0).max(min_y);
    let pos_y = (anchor.bottom() + 8.0).clamp(min_y, max_y);
    let bg = if theme.is_light {
        unorm_tint(theme.surface_container_high, 0.98)
    } else {
        unorm_tint(theme.surface_container, 0.98)
    };
    let area_resp = egui::Area::new(egui::Id::new("bong_account_popover"))
        .order(Order::Tooltip)
        .movable(false)
        .fade_in(false)
        .constrain(true)
        .default_width(pop_w)
        .fixed_pos(pos2(pos_x, pos_y))
        .show(ctx, |ui| {
            Frame::new()
                .fill(bg)
                .corner_radius(CornerRadius::same(16))
                .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.12)))
                .inner_margin(Margin::same(pad))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: unorm_black(0.32),
                })
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    if let Some(prof) = account.profile.clone() {
                        ui.horizontal(|ui| {
                            if let Some(cache) = artwork {
                                crate::ui::classic::widgets::paint_avatar(
                                    ui,
                                    cache,
                                    prof.avatar_url.as_deref(),
                                    44.0,
                                    theme,
                                );
                            } else {
                                let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::empty());
                                ui.painter().circle_filled(
                                    r.center(),
                                    22.0,
                                    theme.surface_container_high,
                                );
                            }
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(prof.display_name())
                                            .font(theme.semibold(14.5))
                                            .color(theme.on_surface),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                if !prof.permalink.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("@{}", prof.permalink))
                                                .font(theme.ui_font(12.0))
                                                .color(theme.on_surface_variant),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                            });
                        });
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {} • {} {} • {} {}",
                                format_compact_count(prof.followers_count),
                                theme.tr("người theo dõi", "followers"),
                                format_compact_count(prof.followings_count),
                                theme.tr("đang theo dõi", "following"),
                                prof.playlist_count,
                                theme.tr("playlist", "playlists")
                            ))
                            .font(theme.ui_font(11.5))
                            .color(theme.on_surface_variant),
                        );
                        ui.add_space(12.0);
                        let (sec_fill, _, sec_fg) = theme.secondary_button();
                        let btn_w = ui.available_width();
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(theme.tr("Hồ sơ của tôi", "My profile"))
                                        .font(theme.medium(13.0))
                                        .color(sec_fg),
                                )
                                .fill(sec_fill)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(btn_w, 34.0))
                                .corner_radius(CornerRadius::same(10)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            view_actions.open_my_profile = true;
                            account.popover_open = false;
                        }
                        ui.add_space(6.0);
                        let sync_label = if account.is_syncing {
                            theme.tr("Đang đồng bộ...", "Syncing...")
                        } else {
                            theme.tr("Đồng bộ lại", "Sync now")
                        };
                        if ui
                            .add_enabled(
                                !account.is_syncing,
                                egui::Button::new(
                                    egui::RichText::new(sync_label)
                                        .font(theme.medium(13.0))
                                        .color(sec_fg),
                                )
                                .fill(sec_fill)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(btn_w, 34.0))
                                .corner_radius(CornerRadius::same(10)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            view_actions.sync_account = true;
                        }
                        ui.add_space(6.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(theme.tr("Đăng xuất", "Sign out"))
                                        .font(theme.medium(13.0))
                                        .color(theme.on_surface),
                                )
                                .fill(unorm_ink(theme.is_light, 0.08))
                                .stroke(Stroke::NONE)
                                .min_size(vec2(btn_w, 34.0))
                                .corner_radius(CornerRadius::same(10)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            view_actions.sign_out = true;
                            account.popover_open = false;
                        }
                    } else {
                        ui.label(
                            egui::RichText::new(theme.tr("Tài khoản SoundCloud", "SoundCloud Account"))
                                .font(theme.semibold(14.5))
                                .color(theme.on_surface),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(theme.tr(
                                "Đăng nhập để đồng bộ Bảng tin, Bài đã thích và Playlist của bạn.",
                                "Sign in to sync your Feed, Likes, and Playlists.",
                            ))
                            .font(theme.ui_font(12.0))
                            .color(theme.on_surface_variant),
                        );
                        ui.add_space(12.0);
                        let (cta_fill, _, cta_fg) = theme.primary_cta();
                        let btn_w = ui.available_width();
                        let busy = account.is_signing_in || account.is_loading_profile;
                        let primary_label = if account.is_signing_in {
                            theme.tr("Đang mở cửa sổ đăng nhập...", "Opening sign-in window...")
                        } else if account.is_loading_profile {
                            theme.tr("Đang tải hồ sơ...", "Loading profile...")
                        } else {
                            theme.tr("Đăng nhập SoundCloud", "Sign in to SoundCloud")
                        };
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(
                                    egui::RichText::new(primary_label)
                                        .font(theme.semibold(13.0))
                                        .color(cta_fg),
                                )
                                .fill(cta_fill)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(btn_w, 36.0))
                                .corner_radius(CornerRadius::same(10)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            view_actions.start_signin_webview = true;
                            account.status_error = None;
                        }

                        ui.add_space(8.0);
                        let toggle_text = if account.manual_token_open {
                            theme.tr(
                                "▾ Nhập oauth_token thủ công",
                                "▾ Enter oauth_token manually",
                            )
                        } else {
                            theme.tr(
                                "▸ Nhập oauth_token thủ công",
                                "▸ Enter oauth_token manually",
                            )
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(toggle_text)
                                        .font(theme.ui_font(12.0))
                                        .color(theme.on_surface_variant),
                                )
                                .frame(false),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            account.manual_token_open = !account.manual_token_open;
                        }

                        if account.manual_token_open {
                            ui.add_space(4.0);
                            let edit = egui::TextEdit::singleline(&mut account.manual_token_input)
                                .password(true)
                                .hint_text(theme.tr(
                                    "Dán cookie oauth_token...",
                                    "Paste oauth_token cookie...",
                                ))
                                .desired_width(btn_w);
                            let resp = ui.add(edit);
                            let submit_enter = resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            ui.add_space(6.0);
                            let (sec_fill, _, sec_fg) = theme.secondary_button();
                            let can_submit = !account.manual_token_input.trim().is_empty() && !busy;
                            let clicked_submit = ui
                                .add_enabled(
                                    can_submit,
                                    egui::Button::new(
                                        egui::RichText::new(theme.tr("Xác nhận", "Confirm"))
                                            .font(theme.medium(12.5))
                                            .color(sec_fg),
                                    )
                                    .fill(sec_fill)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(btn_w, 32.0))
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked();
                            if (clicked_submit || submit_enter) && can_submit {
                                let raw = std::mem::take(&mut account.manual_token_input);
                                view_actions.submit_manual_token = Some(raw);
                                account.manual_token_open = false;
                                account.popover_open = false;
                            }
                        }
                    }

                    if let Some(ref err) = account.status_error {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(err)
                                .font(theme.ui_font(11.5))
                                .color(Color32::from_rgb(0xEF, 0x6C, 0x6C)),
                        );
                    }
                    });
                });
        });

    let pop_rect = area_resp.response.rect;
    let outside_click = ctx.input(|i| {
        i.pointer.primary_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !pop_rect.contains(p) && !anchor.contains(p))
    });
    if outside_click {
        account.popover_open = false;
        account.manual_token_open = false;
        account.manual_token_input.clear();
    }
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

pub(crate) const START_NOTCH_W: f32 = NOTCH_PAD_EDGE + NOTCH_BTN_W + NOTCH_PAD_IN;

pub(crate) fn paint_start_notch(
    painter: &egui::Painter,
    origin: Pos2,
    aa_px: f32,
    alpha: f32,
) -> Rect {
    const SEGMENTS: usize = 12;
    let body = Rect::from_min_size(origin, vec2(START_NOTCH_W, NOTCH_H));
    let fill = unorm_black(0.42 * alpha.clamp(0.0, 1.0));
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

#[derive(Debug, Clone)]
pub(crate) struct NavRailGeometry {
    pub rail_rect: Rect,
    pub hamburger_center: Pos2,
    pub item_icon_centers: Vec<(NavDestination, Pos2)>,
}

impl Default for NavRailGeometry {
    fn default() -> Self {
        Self {
            rail_rect: Rect::NOTHING,
            hamburger_center: Pos2::ZERO,
            item_icon_centers: Vec::new(),
        }
    }
}

#[cfg(test)]
pub fn render_nav_rail(
    ctx: &egui::Context,
    theme: &BongTheme,
    rail_width: f32,
    rail_expanded: &mut bool,
    active: &mut NavDestination,
    mascot_slots: &mut MascotSlots,
    win_actions: &mut WindowActions,
) -> (Option<NavDestination>, bool) {
    render_nav_rail_with_overlay(
        ctx,
        theme,
        rail_width,
        rail_expanded,
        active,
        mascot_slots,
        win_actions,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_nav_rail_with_overlay(
    ctx: &egui::Context,
    theme: &BongTheme,
    rail_width: f32,
    rail_expanded: &mut bool,
    active: &mut NavDestination,
    mascot_slots: &mut MascotSlots,
    win_actions: &mut WindowActions,
    allow_same_tab_click: bool,
) -> (Option<NavDestination>, bool) {
    let (switched, go_home, _geom) = render_nav_rail_measured(
        ctx,
        theme,
        rail_width,
        rail_expanded,
        active,
        mascot_slots,
        win_actions,
        allow_same_tab_click,
    );
    (switched, go_home)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_nav_rail_measured(
    ctx: &egui::Context,
    theme: &BongTheme,
    rail_width: f32,
    rail_expanded: &mut bool,
    active: &mut NavDestination,
    mascot_slots: &mut MascotSlots,
    win_actions: &mut WindowActions,
    allow_same_tab_click: bool,
) -> (Option<NavDestination>, bool, NavRailGeometry) {
    let mut switched = None;
    let mut go_home = false;
    let mut geom = NavRailGeometry {
        rail_rect: Rect::NOTHING,
        hamburger_center: Pos2::ZERO,
        item_icon_centers: Vec::with_capacity(4),
    };
    let label_alpha = ((rail_width - 96.0) / 60.0).clamp(0.0, 1.0);
    let show_tooltip = rail_width < 120.0;

    let panel_resp = egui::SidePanel::left("bong_nav_rail")
        .resizable(false)
        .exact_width(rail_width)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(sidebar_fill(theme))
                .stroke(Stroke::NONE)
                .inner_margin(Margin {
                    left: 12,
                    right: 12,
                    top: 0,
                    bottom: 12,
                }),
        )
        .show(ctx, |ui| {
            let panel_full_rect = Rect::from_min_max(
                pos2(ui.max_rect().left() - 12.0, ui.max_rect().top()),
                pos2(ui.max_rect().right() + 12.0, ui.max_rect().bottom() + 12.0),
            );
            geom.rail_rect = panel_full_rect;

            if theme.classic.sidebar_border > 0.0 {
                let edge_x = panel_full_rect.right().min(ctx.screen_rect().right()) - 0.5;
                ui.painter().line_segment(
                    [
                        pos2(edge_x, panel_full_rect.top()),
                        pos2(edge_x, panel_full_rect.bottom()),
                    ],
                    Stroke::new(
                        1.0_f32,
                        unorm_ink(theme.is_light, theme.classic.sidebar_border),
                    ),
                );
            }

            if theme.classic.sidebar == SidebarStyle::Transparent {
                let hairline = if theme.is_light {
                    unorm_black(0.06)
                } else {
                    unorm_white(0.05)
                };
                let edge_x = panel_full_rect.right().min(ctx.screen_rect().right());
                ui.painter().line_segment(
                    [pos2(edge_x, ui.max_rect().top()), pos2(edge_x, ui.max_rect().bottom())],
                    Stroke::new(1.0_f32, hairline),
                );
            }

            // Full-bleed brand header at y = 0 (`≡ Bông` + Mascot Slot #1 + window drag strip).
            // Center hamburger strictly on `panel_full_rect.left() + 32.0` (= collapsed `rail_rect.center().x`).
            let header_rect = Rect::from_min_size(
                ui.max_rect().min,
                vec2(ui.available_width(), TOP_BAR_HEIGHT),
            );
            let mut brand_right = header_rect.left();
            ui.allocate_ui_with_layout(
                header_rect.size(),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // inner_margin.left is 12.0; adding 2.0 puts 36x36 button center at 12 + 2 + 18 = 32.0!
                    ui.add_space(2.0);
                    let (menu_rect, menu_resp) =
                        ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                    geom.hamburger_center = menu_rect.center();
                    if menu_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter()
                            .circle_filled(menu_rect.center(), 17.0, unorm_ink(theme.is_light, 0.08));
                    }
                    icons::paint_hamburger_icon(ui.painter(), menu_rect.center(), theme.on_surface);
                    if menu_resp.clicked() {
                        *rail_expanded = !*rail_expanded;
                        ctx.request_repaint();
                    }
                    brand_right = menu_rect.right();

                    if label_alpha > 0.02 {
                        let (slot_rect, _) =
                            ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                        mascot_slots.top_left_rect = Some(slot_rect);

                        let title_font = theme.display(18.0);
                        let title_col = theme.on_surface.gamma_multiply(label_alpha);
                        let title_w = ui
                            .painter()
                            .layout_no_wrap("Bông".to_owned(), title_font.clone(), title_col)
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
                            title_col,
                        );
                        if title_resp.clicked() {
                            go_home = true;
                        }
                        brand_right = title_rect.right();
                    } else {
                        mascot_slots.top_left_rect = Some(Rect::from_min_size(
                            pos2(menu_rect.right() + 4.0, menu_rect.top() + 1.0),
                            vec2(34.0, 34.0),
                        ));
                    }
                },
            );
            if header_rect.right() > brand_right + 6.0 {
                let drag_rect = Rect::from_min_max(
                    pos2(brand_right + 4.0, header_rect.top()),
                    header_rect.max,
                );
                let drag_resp = ui.interact(
                    drag_rect,
                    ui.make_persistent_id("bong_sidebar_header_drag"),
                    Sense::click_and_drag(),
                );
                handle_drag_response(&drag_resp, win_actions);
            }

            ui.add_space(6.0);

            for (dest, _) in NAV_MAIN_ITEMS {
                let label = i18n::nav_label(theme.lang, dest);
                let (d, icon_center) = render_nav_item_row(
                    ui,
                    theme,
                    dest,
                    label,
                    active,
                    label_alpha,
                    show_tooltip,
                    allow_same_tab_click,
                );
                geom.item_icon_centers.push((dest, icon_center));
                if d.is_some() {
                    switched = d;
                }
                ui.add_space(3.0);
            }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                if theme.classic.player_bar_floating {
                    // Just clear the floating bar: the full page spacer left a dead gap under "Cài đặt".
                    ui.add_space((theme.page_bottom_spacer() - 16.0).max(0.0));
                }
                let (d, icon_center) = render_nav_item_row(
                    ui,
                    theme,
                    NavDestination::Settings,
                    i18n::nav_label(theme.lang, NavDestination::Settings),
                    active,
                    label_alpha,
                    show_tooltip,
                    allow_same_tab_click,
                );
                geom.item_icon_centers
                    .push((NavDestination::Settings, icon_center));
                if d.is_some() {
                    switched = d;
                }
            });
        });

    let _ = panel_resp;
    (switched, go_home, geom)
}

#[allow(clippy::too_many_arguments)]
fn render_nav_item_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    dest: NavDestination,
    label: &str,
    active: &mut NavDestination,
    label_alpha: f32,
    show_tooltip: bool,
    allow_same_tab_click: bool,
) -> (Option<NavDestination>, Pos2) {
    let is_active = *active == dest;
    let row_w = ui.available_width();
    let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, NAV_ITEM_H), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let neutral_active = unorm_ink(theme.is_light, theme.classic.nav_item.selected_alpha);
    let nh = anim_bool_timed(
        ui.ctx(),
        resp.id.with("nh"),
        resp.hovered() && !is_active,
        theme.scaled_anim_secs(0.14),
    );
    let neutral_hover = unorm_ink(theme.is_light, theme.classic.nav_item.hover_alpha * nh);

    let radius = CornerRadius::same(theme.classic.nav_radius.min(10));
    let (ink, ink_fill) = if theme.is_light {
        (Color32::WHITE, TEXT_LIGHT)
    } else {
        (Color32::BLACK, Color32::WHITE)
    };
    let inverse_active = is_active && theme.classic.nav_style == NavStyle::Inverse;

    if is_active {
        match theme.classic.nav_style {
            NavStyle::Pill => {
                let fill = if theme.accent_controls {
                    theme.primary_container
                } else {
                    neutral_active
                };
                ui.painter().rect_filled(row_rect, radius, fill);
            }
            NavStyle::Inverse => {
                ui.painter().rect_filled(row_rect, radius, ink_fill);
            }
            NavStyle::LeftBar => {
                let sel = if theme.is_light {
                    0.12
                } else {
                    theme.classic.nav_item.selected_alpha
                };
                ui.painter()
                    .rect_filled(row_rect, radius, unorm_ink(theme.is_light, sel));
                let bar = Rect::from_center_size(
                    pos2(row_rect.left() + 2.0, row_rect.center().y),
                    vec2(3.0, 16.0),
                );
                ui.painter()
                    .rect_filled(bar, CornerRadius::same(2), theme.primary);
            }
        }
    } else if nh > 0.004 {
        ui.painter().rect_filled(row_rect, radius, neutral_hover);
    }

    let fg = if inverse_active {
        ink
    } else if is_active {
        if theme.accent_controls && theme.classic.nav_style == NavStyle::Pill {
            theme.on_primary_container
        } else {
            theme.on_surface
        }
    } else if resp.hovered() {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    let slide_x = if label_alpha > 0.02 {
        theme.classic.nav_item.slide_px * nh
    } else {
        0.0
    };
    // inner_margin.left == 12.0, collapsed row_w == 40.0 -> row_rect.left() + 20.0 == 32.0 == rail_rect.center().x!
    let icon_center = pos2(row_rect.left() + 20.0 + slide_x, row_rect.center().y);
    draw_nav_icon(ui.painter(), theme.classic.id, dest, icon_center, fg);

    if label_alpha > 0.02 {
        let text_color = fg.gamma_multiply(label_alpha);
        let font = if is_active {
            theme.medium(14.0)
        } else {
            theme.regular(14.0)
        };
        ui.painter().text(
            pos2(row_rect.left() + 42.0 + slide_x, row_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            text_color,
        );
    }
    if show_tooltip {
        resp.clone().on_hover_text(label);
    }

    let switched = if resp.clicked() && (*active != dest || allow_same_tab_click) {
        *active = dest;
        Some(dest)
    } else {
        None
    };
    (switched, icon_center)
}

fn draw_nav_icon(
    painter: &egui::Painter,
    preset: crate::ui::classic::preset::PresetId,
    dest: NavDestination,
    c: Pos2,
    fg: Color32,
) {
    let key = match dest {
        NavDestination::Home => IconKey::Home,
        NavDestination::Explore => IconKey::Explore,
        NavDestination::Feed => IconKey::Feed,
        NavDestination::Search => IconKey::Search,
        NavDestination::Library => IconKey::Library,
        NavDestination::Settings => IconKey::Gear,
        NavDestination::Artist => IconKey::Artist,
    };
    vector::paint_icon_for_preset(painter, preset, key, c, 21.0, fg);
}

pub fn top_fade_alpha(page_scrolled: f32) -> f32 {
    if page_scrolled <= 8.0 {
        0.0
    } else {
        ((page_scrolled - 8.0) / 36.0).clamp(0.0, 1.0)
    }
}

pub fn smooth_vgradient(rect: Rect, top_col: Color32, bot_col: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    append_vgradient_rows(&mut mesh, rect, top_col, bot_col, false);
    mesh
}

pub fn paint_page_top_fade(
    painter: &egui::Painter,
    panel_rect: Rect,
    theme: &BongTheme,
    page_scrolled: f32,
) {
    if theme.classic.under_top
        || theme.classic.top_bar_solid
        || !page_scrolled.is_finite()
        || page_scrolled <= TOP_BAR_GLASS_SCROLL_THRESHOLD
    {
        return;
    }
    let on = top_fade_alpha(page_scrolled);
    if let Some([band_alpha, band_h]) = theme.classic.top_bar_band {
        let grad_rect = Rect::from_min_max(
            panel_rect.left_top(),
            pos2(panel_rect.right(), panel_rect.top() + band_h),
        );
        let (frosted, fade, scrolled) = top_bar_frost_layout(
            grad_rect,
            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
            page_scrolled,
        );
        if should_paint_top_bar_glass(theme, page_scrolled) && scrolled > 0.001 {
            if let Some(glass) = theme.classic.top_bar_glass {
                paint_frosted_glass_ex(
                    painter,
                    frosted,
                    0.0,
                    glass,
                    scrolled,
                    true,
                    fade,
                    0.0,
                );
            }
        }
        if on > 0.0 {
            let top_col = if theme.is_light {
                unorm_white(band_alpha.max(0.85) * on)
            } else {
                unorm_black(band_alpha * on)
            };
            painter.add(egui::Shape::mesh(smooth_vgradient(
                grad_rect,
                top_col,
                Color32::TRANSPARENT,
            )));
        }
    } else if on > 0.0 {
        let fade_col = top_fade_color(theme).gamma_multiply(on);
        let top_band = Rect::from_min_max(
            panel_rect.left_top(),
            pos2(panel_rect.right(), panel_rect.top() + TOP_BAR_HEIGHT),
        );
        if should_paint_top_bar_glass(theme, page_scrolled) {
            if let Some(glass) = theme.classic.top_bar_glass {
                paint_frosted_glass(painter, top_band, 0.0, glass, on);
            }
        }
        painter.rect_filled(top_band, CornerRadius::ZERO, fade_col);
        let grad_band = Rect::from_min_max(
            pos2(panel_rect.left(), panel_rect.top() + TOP_BAR_HEIGHT),
            pos2(
                panel_rect.right(),
                panel_rect.top() + TOP_BAR_HEIGHT + TOP_FADE_BAND_H,
            ),
        );
        painter.add(egui::Shape::mesh(smooth_vgradient(
            grad_band,
            fade_col,
            Color32::TRANSPARENT,
        )));
    }
}

pub fn sidebar_fill(theme: &BongTheme) -> Color32 {
    if theme.preset == ThemePreset::LinuxRice {
        return theme.panel_fill(theme.surface_container_low);
    }
    match theme.classic.sidebar {
        SidebarStyle::Transparent => Color32::TRANSPARENT,
        SidebarStyle::Solid => {
            if theme.flat_bg {
                theme.flat_color.unwrap_or(theme.surface_container_low)
            } else if theme.is_light {
                theme.surface_container_low
            } else {
                theme
                    .classic
                    .bar_color
                    .unwrap_or(Color32::from_rgb(0x05, 0x05, 0x05))
            }
        }
        SidebarStyle::Glass => {
            if theme.flat_bg {
                theme.flat_color.unwrap_or(theme.surface_container_low)
            } else if !theme.glass_on {
                theme.surface_container_low
            } else if theme.is_light {
                unorm_white(0.70)
            } else {
                let a = theme.classic.sidebar_alpha.unwrap_or(0.28);
                unorm_black(a)
            }
        }
    }
}

pub fn central_fill(theme: &BongTheme) -> Color32 {
    if theme.preset == ThemePreset::LinuxRice {
        theme.central_panel_fill()
    } else if let Some([a, _]) = theme.classic.sheet {
        unorm_ink(theme.is_light, a)
    } else {
        Color32::TRANSPARENT
    }
}

pub fn top_fade_color(theme: &BongTheme) -> Color32 {
    if theme.preset == ThemePreset::LinuxRice {
        theme.central_panel_fill()
    } else if theme.is_light {
        unorm_tint(theme.surface, 220.0 / 255.0)
    } else if theme.flat_bg {
        let base = theme.flat_color.unwrap_or(theme.surface);
        unorm_tint(base, 220.0 / 255.0)
    } else {
        unorm_tint(theme.surface, 215.0 / 255.0)
    }
}

pub fn ambient_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
    let c = |a: u8| unorm_tint(accent, f32::from(a) / 255.0);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), c(35));
    mesh.colored_vertex(rect.right_top(), c(20));
    mesh.colored_vertex(rect.right_bottom(), c(6));
    mesh.colored_vertex(rect.left_bottom(), c(14));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

pub(crate) fn backdrop_scrim(theme: &BongTheme, dim: f32) -> Color32 {
    let a = crate::ui::classic::backdrop::scrim_alpha(dim, theme.bg_brightness);
    unorm_tint(theme.surface, a)
}

/// Light Mode on a cover preset ignores the cover image entirely (SoundCloud art is often dark or
/// muddy): a `#FAFAFC` canvas with a faint OKLCH tint of the cover that fades toward it.
pub(crate) fn light_clean_backdrop(theme: &BongTheme, wants_cover: bool) -> bool {
    theme.is_light && wants_cover
}

/// Diagonal 2-stop overlay: transparent (the tinted surface shows) -> opaque `#FAFAFC`.
pub(crate) fn light_gradient_mesh(rect: Rect) -> Mesh {
    let mut mesh = Mesh::default();
    let a = |t: f32| unorm_tint(crate::ui::artwork::LIGHT_BASE, t);
    for (p, t) in [
        (rect.left_top(), 0.0),
        (rect.right_top(), 0.5),
        (rect.right_bottom(), 1.0),
        (rect.left_bottom(), 0.5),
    ] {
        mesh.colored_vertex(p, a(t));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

/// Paints the flat preset surface, or the 1-pass `64x64` HLSL `Kawarp` backdrop (`page_bg` policy)
/// on `Order::Background`. Returns `true` while crossfade is active.
#[allow(clippy::too_many_arguments)]
pub fn paint_ambient_backdrop_ex(
    ctx: &egui::Context,
    theme: &BongTheme,
    cover_accent: Option<Color32>,
    raw_cover_accent: Option<Color32>,
    bg_time: f64,
    audio_level: f32,
    is_playing: bool,
    cover_url: Option<&str>,
    small: Option<&egui::ColorImage>,
    page_backdrop: &mut CoverBackdrop,
    now_secs: f64,
) -> bool {
    let screen = ctx.screen_rect();
    if screen.width() <= 1.0 || screen.height() <= 1.0 {
        return false;
    }
    let painter = ctx.layer_painter(egui::LayerId::background());
    let base_surface = if theme.flat_bg {
        theme.flat_color.unwrap_or(theme.surface)
    } else {
        theme.surface
    };
    let wants_cover = theme.classic.cover_on_pages(theme.flat_bg);
    let light_clean = light_clean_backdrop(theme, wants_cover);
    let scrim = if theme.dim_bright && !theme.is_light && wants_cover {
        let cover_luma = small.map_or(0.0, crate::ui::classic::backdrop::mean_luma);
        let base_a = crate::ui::classic::backdrop::scrim_alpha(
            theme.classic.page_dim,
            theme.bg_brightness,
        );
        let base_keep = (1.0 - base_a).clamp(0.02, 1.0);
        let keep = base_keep * crate::ui::classic::backdrop::readable_dim(cover_luma * base_keep);
        unorm_tint(theme.surface, (1.0 - keep).clamp(0.0, 0.95))
    } else {
        backdrop_scrim(theme, theme.classic.page_dim)
    };
    let cover_alpha = theme.classic.page_cover_alpha;
    let base_surface = if light_clean {
        crate::ui::artwork::light_tint_for_accent(raw_cover_accent)
    } else {
        base_surface
    };
    let crossfade_secs = theme.scaled_anim_secs(theme.classic.crossfade_secs);
    page_backdrop.set_contrast(theme.classic.page_contrast);
    let luma_floor = if matches!(theme.classic.page_bg, PageBg::Static) && !theme.is_light {
        theme.classic.page_luma_floor
    } else {
        0.0
    };
    page_backdrop.set_luma_floor(luma_floor);
    page_backdrop.set_light(theme.is_light);
    let frame: BackdropFrame = page_backdrop.step(
        ctx,
        theme.classic.id,
        wants_cover && !light_clean,
        cover_url,
        small,
        raw_cover_accent,
        theme.classic.resolved_page_saturation(),
        theme.dim_bright,
        base_surface,
        scrim,
        cover_alpha,
        now_secs,
        crossfade_secs,
    );

    if theme.flat_bg {
        paint_kawarp_frame(&painter, screen, frame, KawarpUniforms::default());
        return frame.animating;
    }

    let drifting = theme.anim_bg && theme.bg_speed > 0.0;
    let static_bg = matches!(theme.classic.page_bg, PageBg::Static);
    let animated_kawarp = drifting && !static_bg && wants_cover;
    let pulse = if animated_kawarp && is_playing {
        kawarp_beat_pulse(audio_level, 0.0, 1.0)
    } else {
        0.0
    };
    let scale = if static_bg {
        theme.classic.page_scale.max(1.0)
    } else {
        theme.classic.page_scale.max(1.12) + pulse
    };
    paint_kawarp_frame(
        &painter,
        screen,
        frame,
        KawarpUniforms {
            time: bg_time as f32,
            intensity: if animated_kawarp { 0.9 } else { 0.0 },
            scale,
            saturation: theme.classic.resolved_page_saturation(),
            contrast: theme.classic.page_contrast,
            dither: KAWARP_DEFAULT_DITHER,
            rotate: 0.0,
        },
    );

    if light_clean {
        painter.add(egui::Shape::mesh(light_gradient_mesh(screen)));
        return frame.animating;
    }

    if wants_cover && frame.cur.tex.is_some() {
        return frame.animating;
    }

    if theme.sync_page_bg && theme.classic.ambient_cover_sync {
        if let Some(raw_accent) = cover_accent {
            let wash = attenuate_wash_color(
                raw_accent,
                theme.dim_bright,
                theme.bg_brightness,
                theme.is_light,
            );
            painter.add(egui::Shape::mesh(ambient_wash_mesh(screen, wash)));
        }
    }
    frame.animating
}

#[allow(dead_code)]
pub fn handle_edge_resize_hit_targets_reexport(
    ctx: &egui::Context,
    window_maximized: bool,
    actions: &mut WindowActions,
) {
    crate::ui::window_frame::handle_edge_resize_hit_targets(ctx, window_maximized, actions);
}

#[allow(dead_code)]
pub fn resize_dir_smoke(_dir: ResizeDirection) {}

#[cfg(test)]
mod tests {
    #[test]
    fn light_base_is_bright_even_for_pitch_black_cover() {
        let t = crate::ui::artwork::light_tint_for_accent(Some(Color32::BLACK));
        assert!(t.r() >= 240 && t.g() >= 240 && t.b() >= 240, "{t:?}");
    }
    #[test]
    fn unified_notch_body_grows_with_items_and_stays_pinned_right() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let px = 1.0;
        let bare = notch_body_rect(screen, 0.0, px);
        assert_eq!(bare.width(), notch_width(0.0));
        assert_eq!(bare.height(), NOTCH_H);
        assert_eq!(bare.right(), screen.right());
        assert_eq!(bare.top(), screen.top());
        let with_avatar = notch_body_rect(screen, NOTCH_ACTION_SLOT_W, px);
        assert_eq!(with_avatar.width(), NOTCH_W);
        assert_eq!(
            with_avatar.width() - bare.width(),
            NOTCH_SEP + NOTCH_ACTION_SLOT_W
        );
        let slot = notch_action_slot_rect(screen);
        assert_eq!(slot.width(), NOTCH_ACTION_SLOT_W);
        assert_eq!(slot.height(), NOTCH_AVATAR);
        assert_eq!(slot.center().x, notch_items_right(screen) - NOTCH_ACTION_SLOT_W * 0.5);
        let wide = notch_body_rect(screen, 140.0, px);
        assert!(wide.left() < with_avatar.left());
        assert_eq!(wide.right(), screen.right());
        // Items end left of the divider, which sits left of the window buttons.
        assert_eq!(
            notch_items_right(screen) + NOTCH_SEP + NOTCH_BUTTONS_W + NOTCH_PAD_EDGE,
            screen.right()
        );
    }

    #[test]
    fn notch_fill_is_strict_unorm_for_dark_and_light() {
        assert_eq!(notch_fill(false), unorm_black(0.42));
        assert_eq!(notch_fill(true), unorm_white(0.55));
    }

    #[test]
    fn scrollbar_top_clears_notch() {
        assert!(scrollbar_clear_top(0.0, 0.0) >= NOTCH_H);
        assert!(scrollbar_clear_top(10.0, 0.0) >= NOTCH_H);
        assert_eq!(scrollbar_clear_top(200.0, 0.0), 200.0);
    }

    use super::*;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::window_frame::handle_edge_resize_hit_targets;

    #[test]
    fn collapsed_sidebar_hamburger_and_nav_icons_align_to_rail_center_within_half_px() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let mut rail_expanded = false;
        let mut active = NavDestination::Home;
        let mut mascot_slots = MascotSlots::default();
        let mut actions = WindowActions::default();
        let mut geom = NavRailGeometry::default();

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let (_, _, g) = render_nav_rail_measured(
                    ctx,
                    &theme,
                    RAIL_COLLAPSED_W,
                    &mut rail_expanded,
                    &mut active,
                    &mut mascot_slots,
                    &mut actions,
                    false,
                );
                geom = g;
            },
        );

        let rail_cx = geom.rail_rect.center().x;
        assert!(
            (geom.rail_rect.width() - RAIL_COLLAPSED_W).abs() <= 0.5,
            "expected 64px collapsed rail, got {}",
            geom.rail_rect.width()
        );
        assert!(
            (geom.hamburger_center.x - rail_cx).abs() <= 0.5,
            "hamburger x={} vs rail center x={rail_cx}",
            geom.hamburger_center.x
        );
        assert_eq!(geom.item_icon_centers.len(), 5);
        for (dest, pos) in &geom.item_icon_centers {
            assert!(
                (pos.x - rail_cx).abs() <= 0.5,
                "{dest:?} icon x={} drifted from rail center x={rail_cx}",
                pos.x
            );
        }
    }

    #[test]
    fn ambient_fills_are_translucent_and_subtle() {
        let solid = BongTheme::from_preset(ThemePreset::BongWarm);
        assert_eq!(sidebar_fill(&solid), Color32::from_rgb(0x05, 0x05, 0x05));
        assert_eq!(central_fill(&solid), Color32::TRANSPARENT);

        let clarity = BongTheme::from_appearance(
            &crate::ui::classic::preset::AppearanceConfig {
                preset: crate::ui::classic::preset::PresetId::Clarity,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(sidebar_fill(&clarity), unorm_black(0.55));
        assert_eq!(central_fill(&clarity), Color32::TRANSPARENT);
        let amr = BongTheme::from_appearance(
            &crate::ui::classic::preset::AppearanceConfig {
                preset: crate::ui::classic::preset::PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(amr.classic.page_bg, PageBg::Static);
        assert_eq!(central_fill(&amr), Color32::TRANSPARENT);

        let m = ambient_wash_mesh(Rect::from_min_size(Pos2::ZERO, vec2(10.0, 10.0)), Color32::RED);
        assert!(m.vertices.iter().all(|v| v.color.a() as f32 / 255.0 <= 0.14));
    }

    #[test]
    fn light_clean_backdrop_ignores_cover_and_keeps_solid_presets_solid() {
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
        for id in PresetId::ALL {
            let mk = |mode| {
                BongTheme::from_appearance(
                    &AppearanceConfig { preset: id, theme_mode: mode, ..Default::default() },
                    None,
                    Color32::WHITE,
                    false,
                )
            };
            let (light, dark) = (mk(ThemeMode::Light), mk(ThemeMode::Dark));
            let wants = light.classic.cover_on_pages(false);
            assert_eq!(light_clean_backdrop(&light, wants), wants, "{id:?}");
            assert!(!light_clean_backdrop(&dark, wants), "{id:?} dark keeps Kawarp");
        }
        let m = light_gradient_mesh(Rect::from_min_size(Pos2::ZERO, vec2(10.0, 10.0)));
        assert_eq!(m.vertices[0].color, Color32::TRANSPARENT);
        assert_eq!(m.vertices[2].color, unorm_tint(crate::ui::artwork::LIGHT_BASE, 1.0));
    }

    #[test]
    fn foreground_ne_corner_wins_over_top_right_close_button() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let ne_pos = pos2(screen.right() - 2.0, screen.top() + 2.0);
        let mut search_state = SearchBarState::default();
        let mut rail_expanded = false;
        let mut mascot_slots = MascotSlots::default();
        let mut active = NavDestination::Home;
        let mut central_rect = screen;

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(ne_pos)],
                ..Default::default()
            },
            |ctx| {
                let mut actions = WindowActions::default();
                let _ = render_nav_rail(
                    ctx,
                    &theme,
                    200.0,
                    &mut rail_expanded,
                    &mut active,
                    &mut mascot_slots,
                    &mut actions,
                );
                egui::CentralPanel::default().show(ctx, |ui| {
                    central_rect = ui.max_rect();
                });
                let _ = render_floating_search_header(
                    ctx,
                    &theme,
                    central_rect,
                    &mut search_state,
                    false,
                    0.0,
                    &mut actions,
                );
                render_window_controls(ctx, &theme, false, 1.0, &mut actions);
                handle_edge_resize_hit_targets(ctx, false, &mut actions);
            },
        );

        let mut actions = WindowActions::default();
        let _output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(ne_pos),
                    egui::Event::PointerButton {
                        pos: ne_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let _ = render_nav_rail(
                    ctx,
                    &theme,
                    200.0,
                    &mut rail_expanded,
                    &mut active,
                    &mut mascot_slots,
                    &mut actions,
                );
                egui::CentralPanel::default().show(ctx, |ui| {
                    central_rect = ui.max_rect();
                });
                let _ = render_floating_search_header(
                    ctx,
                    &theme,
                    central_rect,
                    &mut search_state,
                    false,
                    0.0,
                    &mut actions,
                );
                render_window_controls(ctx, &theme, false, 1.0, &mut actions);
                handle_edge_resize_hit_targets(ctx, false, &mut actions);
            },
        );

        assert_eq!(actions.start_resize, Some(ResizeDirection::NorthEast));
        assert!(!actions.close);
    }

    #[test]
    fn apple_music_refine_under_top_capsule_and_top_bar_reload_without_back_forward() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &crate::ui::classic::preset::AppearanceConfig {
                preset: crate::ui::classic::preset::PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let content_rect = Rect::from_min_max(pos2(200.0, 0.0), pos2(1280.0, 800.0));
        let mut search_state = SearchBarState::default();
        let mut actions = WindowActions::default();

        let mut out = egui::FullOutput::default();
        for f in 0..2 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    let (_, reload, _) = render_floating_search_header(
                        ctx,
                        &theme,
                        content_rect,
                        &mut search_state,
                        false,
                        120.0,
                        &mut actions,
                    );
                    assert!(!reload);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_page_top_fade(ui.painter(), content_rect, &theme, 120.0);
                    });
                },
            );
        }

        let capsule = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.height() - 54.0).abs() < 0.5 && r.fill == unorm_black(0.88) =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("Apple Music Refine dark translucent search capsule");
        assert_eq!(capsule.stroke, Stroke::new(1.0_f32, unorm_white(0.08)));

        let reload_center = pos2(capsule.rect.left() + 27.0, capsule.rect.center().y);
        let mut clicked_reload = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(reload_center),
                    egui::Event::PointerButton {
                        pos: reload_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: reload_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let (_, reload, _) = render_floating_search_header(
                    ctx,
                    &theme,
                    content_rect,
                    &mut search_state,
                    false,
                    120.0,
                    &mut actions,
                );
                clicked_reload = reload;
            },
        );
        assert!(clicked_reload, "clicking Top Bar Reload button must trigger reload");
    }

    #[test]
    fn spicy_top_fade_band_uses_translucent_smooth_gradient_without_opaque_rect() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &crate::ui::classic::preset::AppearanceConfig {
                preset: crate::ui::classic::preset::PresetId::Spicy,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let panel_rect = Rect::from_min_max(pos2(200.0, 0.0), pos2(1280.0, 800.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        paint_page_top_fade(ui.painter(), panel_rect, &theme, 120.0);
                    });
            },
        );

        let has_opaque_band = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => (r.rect.top() - 0.0).abs() < 1.0 && r.fill.a() > 150,
            _ => false,
        });
        assert!(!has_opaque_band, "Spicy top_fade_band must not paint an opaque bar");

        let mesh = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() >= 18 => Some(m),
                _ => None,
            })
            .expect("Spicy top_fade_band smooth_vgradient mesh");
        assert_eq!(mesh.vertices.first().map(|v| v.color), Some(unorm_black(0.35)));
        assert_eq!(mesh.vertices.last().map(|v| v.color), Some(Color32::TRANSPARENT));
        assert!((mesh.vertices.last().map_or(0.0, |v| v.pos.y) - 64.0).abs() < 0.5);

        let frost_reqs: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Callback(cb) => {
                    cb.callback.downcast_ref::<crate::ui::classic::preset::FrostedGlassRequest>()
                }
                _ => None,
            })
            .collect();
        assert_eq!(frost_reqs.len(), 1, "Spicy scrolled Dark top bar must emit 1 frost callback");
        assert_eq!(frost_reqs[0].blur_px, 18.0);
        assert_eq!(frost_reqs[0].saturate, 1.6);
        assert_eq!(frost_reqs[0].contrast, 1.0);
        assert!(frost_reqs[0].contained);
        assert_eq!(frost_reqs[0].fade, 34.0);
        assert_eq!(frost_reqs[0].rect.height(), 48.0);
        assert!(!should_paint_search_glass(&theme, 120.0, true));

        let unscrolled_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        paint_page_top_fade(ui.painter(), panel_rect, &theme, 0.0);
                    });
            },
        );
        let unscrolled_frost = unscrolled_out
            .shapes
            .iter()
            .filter(|cs| matches!(&cs.shape, egui::Shape::Callback(_)))
            .count();
        assert_eq!(unscrolled_frost, 0, "Spicy unscrolled top bar must emit 0 frost callbacks");

        let light_spicy = BongTheme::from_appearance(
            &crate::ui::classic::preset::AppearanceConfig {
                preset: crate::ui::classic::preset::PresetId::Spicy,
                theme_mode: crate::ui::classic::preset::ThemeMode::Light,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            true,
        );
        let light_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| {
                        paint_page_top_fade(ui.painter(), panel_rect, &light_spicy, 120.0);
                    });
            },
        );
        let light_frost = light_out
            .shapes
            .iter()
            .filter(|cs| matches!(&cs.shape, egui::Shape::Callback(_)))
            .count();
        assert_eq!(light_frost, 0, "Spicy Light top bar must emit 0 frost callbacks");
        let light_mesh = light_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() >= 18 => Some(m),
                _ => None,
            })
            .expect("Spicy Light top fade mesh");
        assert_eq!(light_mesh.vertices.first().map(|v| v.color), Some(unorm_white(0.85)));
    }

    #[test]
    fn sidebar_fill_honors_glass_transparent_and_solid_modes() {
        let mut glass = BongTheme::from_preset(ThemePreset::BongWarm);
        glass.classic.sidebar = SidebarStyle::Glass;
        glass.classic.sidebar_alpha = Some(0.35);
        assert_eq!(sidebar_fill(&glass), unorm_black(0.35));

        let mut trans = glass;
        trans.classic.sidebar = SidebarStyle::Transparent;
        assert_eq!(sidebar_fill(&trans), Color32::TRANSPARENT);

        let mut solid = glass;
        solid.classic.sidebar = SidebarStyle::Solid;
        solid.classic.bar_color = Some(Color32::from_rgb(0x05, 0x05, 0x05));
        assert_eq!(sidebar_fill(&solid), Color32::from_rgb(0x05, 0x05, 0x05));

        assert!(NAV_MAIN_ITEMS.iter().any(|(d, _)| *d == NavDestination::Explore));
        assert!(!NAV_MAIN_ITEMS.iter().any(|(d, _)| *d == NavDestination::Search));
    }

    #[test]
    fn clarity_skips_redundant_search_glass_when_top_bar_frosted_or_solid_unscrolled() {
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};

        let clarity_dark = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        // Solid outer page at scroll 0 -> 0 search glass blur passes.
        assert!(!should_paint_search_glass(&clarity_dark, 0.0, false));
        // Once top_bar_glass runs at scroll > 0 -> reuse header frost (no overlapping search glass).
        assert!(!should_paint_search_glass(&clarity_dark, 80.0, true));

        // Better-YTM runs 0 top-bar / search glass (bar only).
        let bytm = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert!(bytm.classic.top_bar_solid);
        assert!(bytm.classic.top_bar_glass.is_none());
        assert!(bytm.classic.search_glass.is_none());
        assert!(bytm.classic.bar_glass.is_some());
        assert!(!should_paint_search_glass(&bytm, 100.0, false));
    }

    #[test]
    fn clarity_dark_and_light_sidebar_fill_luma_floor_and_clean_backdrop() {
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};

        let dark = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(sidebar_fill(&dark), unorm_black(0.55));
        assert_eq!(dark.classic.page_luma_floor, 0.0);
        assert!((dark.classic.nav_item.selected_alpha - 0.10).abs() < 1e-6);
        assert_eq!(dark.classic.page_bg, PageBg::Solid);
        assert_eq!(dark.classic.solid_dark, Color32::from_rgb(0x0C, 0x0A, 0x0E));
        assert_eq!(
            dark.classic.resolved_solid_light(),
            Color32::from_rgb(0xF6, 0xF4, 0xF8)
        );
        let dark_wants_cover = dark.classic.cover_on_pages(dark.flat_bg);
        assert!(!dark_wants_cover);
        assert!(!light_clean_backdrop(&dark, dark_wants_cover));

        let light = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Light,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            true,
        );
        assert_eq!(sidebar_fill(&light), unorm_white(0.70));
        let light_wants_cover = light.classic.cover_on_pages(light.flat_bg);
        assert!(!light_wants_cover);
        assert!(!light_clean_backdrop(&light, light_wants_cover));
        assert_eq!(
            crate::ui::artwork::LIGHT_BASE,
            Color32::from_rgb(0xFA, 0xFA, 0xFC)
        );
        let tint = crate::ui::artwork::light_tint_for_accent(Some(Color32::from_rgb(0x1D, 0xB9, 0x54)));
        assert!(tint.r() >= 220 && tint.g() >= 230 && tint.b() >= 220, "{tint:?}");
        assert_ne!(tint, crate::ui::artwork::LIGHT_BASE);
        let grad = light_gradient_mesh(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0)));
        assert_eq!(grad.vertices[0].color, Color32::TRANSPARENT);
        assert_eq!(
            grad.vertices[2].color,
            unorm_tint(Color32::from_rgb(0xFA, 0xFA, 0xFC), 1.0)
        );
    }

    #[test]
    fn top_bar_frost_layout_is_tight_and_scroll_gated() {
        let header = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, TOP_BAR_HEIGHT));
        let (frosted0, fade0, op0) = top_bar_frost_layout(
            header,
            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
            0.0,
        );
        assert_eq!(frosted0.height(), 48.0);
        assert_eq!(fade0, 34.0);
        assert_eq!(op0, 0.0);
        let (_, _, op_subpixel) = top_bar_frost_layout(
            header,
            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
            0.5,
        );
        assert_eq!(op_subpixel, 0.0, "scroll_y <= 0.5 must emit strictly 0.0 top-bar frost");
        let (_, _, op_just_scrolled) = top_bar_frost_layout(
            header,
            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
            0.6,
        );
        assert!(op_just_scrolled > 0.005, "scroll_y > 0.5 must enable top-bar frost");

        let (frosted120, fade120, op120) = top_bar_frost_layout(
            header,
            crate::ui::classic::search_bar::SEARCH_PILL_HEIGHT,
            120.0,
        );
        assert_eq!(frosted120.height(), 48.0);
        assert_eq!(fade120, 34.0);
        assert_eq!(op120, 1.0);

        let (tall, tall_fade, mid_op) = top_bar_frost_layout(
            Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 120.0)),
            50.0,
            20.0,
        );
        assert_eq!(tall.height(), 56.0);
        assert_eq!(tall_fade, 40.0);
        assert!((mid_op - 0.5).abs() < 1e-6);
    }

    #[test]
    fn clarity_dark_and_light_header_flush_top_no_seam_when_scrolled() {
        use crate::ui::classic::preset::{AppearanceConfig, FrostedGlassRequest, PresetId, ThemeMode};

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let content_rect = Rect::from_min_max(pos2(200.0, 0.0), pos2(1280.0, 800.0));

        for (mode, expect_frost, expected_shade) in [
            (ThemeMode::Dark, true, unorm_black(0.55)),
            (ThemeMode::Light, false, unorm_white(0.94)),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: PresetId::Clarity,
                    theme_mode: mode,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                mode == ThemeMode::Light,
            );
            theme.apply(&ctx);
            let mut search_state = SearchBarState::default();
            let mut actions = WindowActions::default();

            let mut render_at = |scroll: f32| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            content_rect,
                            &mut search_state,
                            false,
                            scroll,
                            &mut actions,
                        );
                    },
                )
            };

            let out0 = render_at(0.0);
            let header_frost_0 = out0
                .shapes
                .iter()
                .filter(|cs| match &cs.shape {
                    egui::Shape::Callback(cb) => cb
                        .callback
                        .downcast_ref::<FrostedGlassRequest>()
                        .is_some_and(|r| r.rect.top() <= 1.0 && r.rect.width() > 500.0),
                    _ => false,
                })
                .count();
            let header_shade_0 = out0
                .shapes
                .iter()
                .filter(|cs| match &cs.shape {
                    egui::Shape::Rect(r) => r.rect.top() <= 1.0 && r.rect.width() > 500.0,
                    egui::Shape::Mesh(m) if m.vertices.len() >= 18 => {
                        m.vertices.first().is_some_and(|v| v.pos.y <= 20.0 && v.pos.x >= 200.0)
                    }
                    _ => false,
                })
                .count();
            assert_eq!(header_frost_0, 0);
            assert_eq!(header_shade_0, 0);

            let out120 = render_at(120.0);
            let frost = out120.shapes.iter().find_map(|cs| match &cs.shape {
                egui::Shape::Callback(cb) => cb
                    .callback
                    .downcast_ref::<FrostedGlassRequest>()
                    .filter(|r| r.rect.top() <= 1.0 && r.rect.width() > 500.0)
                    .copied(),
                _ => None,
            });
            if expect_frost {
                let frost = frost.expect("Clarity Dark header frost at scroll 120.0");
                assert_eq!(frost.rect.top(), screen.top());
                assert!((frost.rect.bottom() - 48.0).abs() < 0.01);
                assert!(frost.contained);
                assert_eq!(frost.fade, 34.0);
                assert_eq!(frost.feather, 0.0);
                assert_eq!(frost.opacity, 1.0);
            } else {
                assert!(frost.is_none(), "Light mode must emit zero frosted glass pass");
            }

            // Shade must be a single contiguous mesh flush with y=0.0 -> y=48.0 (zero AA Rect overlap seam at y=14.0).
            let rect_shades = out120
                .shapes
                .iter()
                .filter(|cs| match &cs.shape {
                    egui::Shape::Rect(r) => r.rect.top() <= 1.0 && r.rect.width() > 500.0,
                    _ => false,
                })
                .count();
            assert_eq!(rect_shades, 0, "{mode:?}: shade must not split Rect + Mesh at y=14px");

            let mesh = out120
                .shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Mesh(m)
                        if m.vertices.len() >= 18
                            && m.vertices.first().is_some_and(|v| v.pos.x >= 200.0) =>
                    {
                        Some(m)
                    }
                    _ => None,
                })
                .expect("Clarity header shade mesh at scroll 120.0");
            assert_eq!(mesh.vertices[0].pos.y, screen.top());
            assert_eq!(mesh.vertices[0].color, expected_shade);
            assert!((mesh.vertices[2].pos.y - 14.0).abs() < 0.01);
            assert_eq!(mesh.vertices[2].color, expected_shade);
            assert!((mesh.vertices.last().map_or(0.0, |v| v.pos.y) - 48.0).abs() < 0.01);
            assert_eq!(mesh.vertices.last().map(|v| v.color), Some(Color32::TRANSPARENT));
            for pair in mesh.vertices.as_chunks::<2>().0.windows(2) {
                assert!(
                    pair[0][0].color.a() >= pair[1][0].color.a(),
                    "{mode:?}: shade alpha must decrease monotonically without seam"
                );
            }
        }
    }

    #[test]
    fn spicy_kawarp_backdrop_passes_3_0_saturation_in_dark_and_pastel_clean_in_light() {
        use crate::ui::classic::backdrop::{CoverBackdrop, KawarpRequest};
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut small = egui::ColorImage::new([64, 64], Color32::from_rgb(0x40, 0x20, 0x70));
        small.pixels[0] = Color32::from_rgb(0xE0, 0x40, 0x80);

        let dark_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let mut bd_dark = CoverBackdrop::new("test_spicy_dark");
        let out_dark = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = paint_ambient_backdrop_ex(
                    ctx,
                    &dark_theme,
                    Some(Color32::from_rgb(0xE0, 0x40, 0x80)),
                    Some(Color32::from_rgb(0xE0, 0x40, 0x80)),
                    1.0,
                    0.5,
                    true,
                    Some("https://example.com/spicy.jpg"),
                    Some(&small),
                    &mut bd_dark,
                    0.0,
                );
            },
        );
        let kawarp_dark: Vec<_> = out_dark
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Callback(cb) => cb.callback.downcast_ref::<KawarpRequest>(),
                _ => None,
            })
            .collect();
        assert_eq!(kawarp_dark.len(), 1, "Spicy Dark must emit 1-pass Kawarp callback");
        assert_eq!(kawarp_dark[0].saturation, 3.0);

        let light_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                theme_mode: ThemeMode::Light,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            true,
        );
        let mut bd_light = CoverBackdrop::new("test_spicy_light");
        let out_light = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = paint_ambient_backdrop_ex(
                    ctx,
                    &light_theme,
                    Some(Color32::from_rgb(0xE0, 0x40, 0x80)),
                    Some(Color32::from_rgb(0xE0, 0x40, 0x80)),
                    1.0,
                    0.5,
                    true,
                    Some("https://example.com/spicy.jpg"),
                    Some(&small),
                    &mut bd_light,
                    0.0,
                );
            },
        );
        assert!(
            light_clean_backdrop(&light_theme, true),
            "Spicy Light must use WCAG-safe pastel clean backdrop"
        );
        let kawarp_light = out_light
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Callback(cb) => cb.callback.downcast_ref::<KawarpRequest>(),
                _ => None,
            })
            .count();
        assert_eq!(kawarp_light, 0, "Spicy Light clean backdrop must not bleed dark cover");
    }

    #[test]
    fn top_bar_glass_gating_skips_at_top_enables_when_scrolled_and_sidebar_never_blurs() {
        use crate::ui::classic::preset::{AppearanceConfig, FrostedGlassRequest, PresetId, ThemeMode};

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let content_rect = Rect::from_min_max(pos2(200.0, 0.0), pos2(1280.0, 800.0));

        let count_glass = |out: &egui::FullOutput| {
            out.shapes
                .iter()
                .filter(|cs| match &cs.shape {
                    egui::Shape::Callback(cb) => {
                        cb.callback.downcast_ref::<FrostedGlassRequest>().is_some()
                    }
                    _ => false,
                })
                .count()
        };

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
            assert!(!should_paint_top_bar_glass(&theme, 0.0));
            assert!(!should_paint_top_bar_glass(&theme, 0.5));
            assert!(should_paint_top_bar_glass(&theme, 0.6));
            assert!(should_paint_top_bar_glass(&theme, 40.0));

            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            theme.apply(&ctx);
            let mut search_state = SearchBarState::default();
            let mut actions = WindowActions::default();

            let mut render_top = |scroll_y: f32| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = render_floating_search_header(
                            ctx,
                            &theme,
                            content_rect,
                            &mut search_state,
                            false,
                            scroll_y,
                            &mut actions,
                        );
                        egui::CentralPanel::default()
                            .frame(Frame::NONE)
                            .show(ctx, |ui| {
                                paint_page_top_fade(ui.painter(), content_rect, &theme, scroll_y);
                            });
                    },
                )
            };

            assert_eq!(
                count_glass(&render_top(0.0)),
                0,
                "{preset:?} Top Bar at scroll_y == 0.0 must emit 0 blur passes"
            );
            assert_eq!(
                count_glass(&render_top(0.5)),
                0,
                "{preset:?} Top Bar at scroll_y == 0.5 must emit 0 blur passes"
            );
            assert_eq!(
                count_glass(&render_top(0.6)),
                1,
                "{preset:?} Top Bar at scroll_y == 0.6 must emit 1 blur pass"
            );

            // Sidebar must never emit Dual Kawase blur passes.
            let mut expanded = true;
            let mut nav = NavDestination::Home;
            let mut slots = MascotSlots::default();
            let mut rail_actions = WindowActions::default();
            let rail_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_nav_rail(
                        ctx,
                        &theme,
                        RAIL_EXPANDED_W,
                        &mut expanded,
                        &mut nav,
                        &mut slots,
                        &mut rail_actions,
                    );
                },
            );
            assert_eq!(
                count_glass(&rail_out),
                0,
                "{preset:?} Sidebar must emit 0 blur passes"
            );
        }
    }

    #[test]
    fn signed_out_account_popover_has_inner_padding_no_left_clipping_and_viewport_clamping() {
        use crate::ui::classic::preset::{AppearanceConfig, PresetId};
        use crate::ui::fonts::configure_vietnamese_fonts;

        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );

        for screen_size in [vec2(1280.0, 720.0), vec2(640.0, 480.0)] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            theme.apply(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, screen_size);
            let mut account = AccountUiState {
                popover_open: true,
                ..Default::default()
            };
            let mut win_actions = WindowActions::default();
            let mut view_actions = ViewsActions::default();

            let mut out = egui::FullOutput::default();
            for t in [0.0_f64, 0.1] {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        render_window_controls_core(
                            ctx,
                            &theme,
                            false,
                            1.0,
                            &mut account,
                            None,
                            &mut win_actions,
                            &mut view_actions,
                        );
                    },
                );
            }

            fn collect_rects(shape: &egui::Shape, out: &mut Vec<Rect>) {
                match shape {
                    egui::Shape::Rect(r) => out.push(r.rect),
                    egui::Shape::Vec(v) => {
                        for s in v {
                            collect_rects(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut rects = Vec::new();
            for cs in &out.shapes {
                collect_rects(&cs.shape, &mut rects);
            }
            let pop_rect = rects
                .into_iter()
                .find(|r| {
                    r.width() >= 240.0
                        && r.width() <= 340.0
                        && r.height() >= 100.0
                        && r.top() >= 30.0
                })
                .expect("account popover outer frame rect");

            assert!(
                pop_rect.left() >= screen.left() + 8.0 && pop_rect.right() <= screen.right() - 8.0,
                "popover {pop_rect:?} must stay clamped inside {screen:?}"
            );

            for expected_prefix in [
                "Tài khoản SoundCloud",
                "Đăng nhập để đồng bộ",
                "▸ Nhập oauth_token thủ công",
            ] {
                let text = out
                    .shapes
                    .iter()
                    .find_map(|cs| match &cs.shape {
                        egui::Shape::Text(t) if t.galley.job.text.starts_with(expected_prefix) => {
                            Some((t.pos, t.galley.size(), cs.clip_rect))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing popover text starting with {expected_prefix:?}"));

                assert!(
                    text.0.x >= pop_rect.left() + 14.0,
                    "{expected_prefix:?} left x={} must sit inside left padding of pop_rect={:?}",
                    text.0.x,
                    pop_rect
                );
                assert!(
                    text.0.x + text.1.x <= pop_rect.right() - 14.0,
                    "{expected_prefix:?} right edge {} must sit inside right padding of pop_rect={:?}",
                    text.0.x + text.1.x,
                    pop_rect
                );
                assert!(
                    text.0.x >= text.2.left(),
                    "{expected_prefix:?} x={} must never be clipped by clip_rect={:?}",
                    text.0.x,
                    text.2
                );
            }
        }
    }
}
