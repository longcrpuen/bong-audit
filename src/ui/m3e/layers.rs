//! Centralized Z-Order Registry for all Material 3 Expressive (M3E) layers.
//!
//! Every surface, overlay, drawer, window chrome, popover, and tooltip in `src/ui/m3e/`
//! MUST obtain its `LayerId`, `Area`, or `Painter` from `M3eLayer` and call
//! `enforce_m3e_layer_stack(ctx)` once per frame.

use egui::{Context, Id, LayerId, Order, Painter, Rect};

/// Single source-of-truth layer stack in strictly ascending z-order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum M3eLayer {
    Backdrop,
    QueueSheet,
    FocusSheet,
    Playbar,
    Mascot,
    DrawerScrim,
    SideDrawer,
    WindowChrome,
    PopoverAndMenu,
    DragOverlay,
    Toast,
    TooltipBubble,
}

impl M3eLayer {
    /// All M3E layers in strictly ascending paint order (bottommost -> topmost).
    #[cfg(test)]
    pub const ALL: [Self; 12] = [
        Self::Backdrop,
        Self::QueueSheet,
        Self::FocusSheet,
        Self::Playbar,
        Self::Mascot,
        Self::DrawerScrim,
        Self::SideDrawer,
        Self::WindowChrome,
        Self::PopoverAndMenu,
        Self::DragOverlay,
        Self::Toast,
        Self::TooltipBubble,
    ];

    #[inline]
    pub const fn order(self) -> Order {
        match self {
            Self::Backdrop => Order::Background,
            Self::QueueSheet | Self::FocusSheet | Self::Playbar | Self::Mascot => Order::Middle,
            Self::DrawerScrim | Self::SideDrawer | Self::WindowChrome => Order::Foreground,
            Self::PopoverAndMenu | Self::DragOverlay | Self::Toast | Self::TooltipBubble => {
                Order::Tooltip
            }
        }
    }

    #[inline]
    pub fn id(self) -> Id {
        let key = match self {
            Self::Backdrop => "m3e_layer_backdrop",
            Self::QueueSheet => "m3e_layer_queue_sheet",
            Self::FocusSheet => "m3e_layer_focus_sheet",
            Self::Playbar => "m3e_layer_playbar",
            Self::Mascot => "m3e_layer_mascot",
            Self::DrawerScrim => "m3e_layer_drawer_scrim",
            Self::SideDrawer => "m3e_layer_side_drawer",
            Self::WindowChrome => "m3e_layer_window_chrome",
            Self::PopoverAndMenu => "m3e_layer_popover_and_menu",
            Self::DragOverlay => "m3e_layer_drag_overlay",
            Self::Toast => "m3e_layer_toast",
            Self::TooltipBubble => "m3e_layer_tooltip_bubble",
        };
        Id::new(key)
    }

    #[inline]
    pub fn layer_id(self) -> LayerId {
        match self {
            Self::Backdrop => LayerId::background(),
            _ => LayerId::new(self.order(), self.id()),
        }
    }

    #[inline]
    pub fn area(self) -> egui::Area {
        egui::Area::new(self.id()).order(self.order())
    }

    /// Fixed-bounds `Area` that guarantees Frame 1 visibility without triggering an invisible
    /// `egui::Area` auto-sizing pass (`Area::show` hides content whenever `AreaState` is absent).
    pub fn fixed_area(self, ctx: &Context, rect: Rect) -> egui::Area {
        let id = self.id();
        let pos = rect.min;
        let size = rect.size();
        if ctx.memory(|m| m.area_rect(id).is_none()) {
            self.area()
                .movable(false)
                .fade_in(false)
                .constrain(false)
                .fixed_pos(pos)
                .default_size(size)
                .show(ctx, |ui| {
                    ui.set_min_size(size);
                });
        }
        self.area()
            .movable(false)
            .fade_in(false)
            .constrain(false)
            .fixed_pos(pos)
            .default_size(size)
    }

    #[inline]
    pub fn area_with(self, id: Id) -> egui::Area {
        egui::Area::new(id).order(self.order())
    }

    #[inline]
    pub fn painter(self, ctx: &Context) -> Painter {
        ctx.layer_painter(self.layer_id())
    }
}

/// Canonical `Id` for floating mascot click-hitbox `Area`s so `layers.rs` can keep them
/// above `Playbar` and `FocusSheet` without any ad-hoc `LayerId::new` outside this module.
#[inline]
pub fn mascot_hit_id(tag: u8) -> Id {
    Id::new(("bong_mascot_hit", tag))
}

/// Raises only the mascot paint layer and its active click-hitbox `Area`s inside `Order::Middle`
/// without reordering Classic's `Order::Foreground` or `Order::Tooltip` layers.
pub fn raise_mascot_layer_for_classic(ctx: &Context) {
    let has_paint = |id: LayerId| ctx.graphics(|g| g.get(id).is_some_and(|l| !l.is_empty()));
    let visible = ctx.memory(|m| m.areas().visible_layer_ids());
    let base = LayerId::new(Order::Middle, Id::new("m3e_layer_mascot_base"));
    let paint_id = M3eLayer::Mascot.layer_id();
    let has_any = has_paint(paint_id)
        || [0u8, 1u8].into_iter().any(|tag| {
            let hit = LayerId::new(Order::Middle, mascot_hit_id(tag));
            visible.contains(&hit) || has_paint(hit)
        });
    if !has_any {
        return;
    }
    ctx.move_to_top(base);
    if has_paint(paint_id) {
        ctx.set_sublayer(base, paint_id);
    }
    for tag in [0u8, 1u8] {
        let hit = LayerId::new(Order::Middle, mascot_hit_id(tag));
        if visible.contains(&hit) || has_paint(hit) {
            ctx.set_sublayer(base, hit);
        }
    }
}

/// Deterministically enforces the exact ascending M3E paint order within each `egui::Order`
/// bucket (`Background`, `Middle`, `Foreground`, `Tooltip`).
///
/// Only promotes layers that actually painted shapes in the current frame so closed drawers or
/// sheets never stay artificially marked visible:
/// - `Order::Background`: `Backdrop` < active egui panels
/// - `Order::Middle`: `QueueSheet` < `FocusSheet` < `Playbar` < `Mascot`
/// - `Order::Foreground`: `DrawerScrim` < `SideDrawer` < `WindowChrome`
/// - `Order::Tooltip`: `PopoverAndMenu` (including dynamic menus) < `DragOverlay` < `Toast` < `TooltipBubble`
pub fn enforce_m3e_layer_stack(ctx: &Context) {
    let has_paint = |id: LayerId| ctx.graphics(|g| g.get(id).is_some_and(|l| !l.is_empty()));
    let visible = ctx.memory(|m| m.areas().visible_layer_ids());

    let bg_backdrop = M3eLayer::Backdrop.layer_id();
    let extra_bg_panels: Vec<LayerId> = visible
        .iter()
        .copied()
        .filter(|id| id.order == Order::Background && *id != bg_backdrop && has_paint(*id))
        .collect();

    // Background: keep Backdrop at bottom; promote active egui panels above it.
    for panel in extra_bg_panels {
        ctx.move_to_top(panel);
    }

    // Raise the anchors together so an Area raising itself on click cannot reorder the sheets.
    for (key, layer) in [
        ("m3e_layer_queue_sheet_base", M3eLayer::QueueSheet),
        ("m3e_layer_focus_sheet_base", M3eLayer::FocusSheet),
        ("m3e_layer_playbar_base", M3eLayer::Playbar),
        ("m3e_layer_mascot_base", M3eLayer::Mascot),
    ] {
        let base = LayerId::new(Order::Middle, Id::new(key));
        ctx.move_to_top(base);
        let id = layer.layer_id();
        if has_paint(id) {
            ctx.set_sublayer(base, id);
        }
        if layer == M3eLayer::Mascot {
            for tag in [0u8, 1u8] {
                let hit = LayerId::new(Order::Middle, mascot_hit_id(tag));
                if visible.contains(&hit) || has_paint(hit) {
                    ctx.set_sublayer(base, hit);
                }
            }
        }
    }

    // Foreground: DrawerScrim (bottom) < SideDrawer < WindowChrome.
    let drawer_scrim = M3eLayer::DrawerScrim.layer_id();
    let side_drawer = M3eLayer::SideDrawer.layer_id();
    let win_chrome = M3eLayer::WindowChrome.layer_id();
    let has_drawer_scrim = has_paint(drawer_scrim);
    let has_side_drawer = has_paint(side_drawer);
    let has_win_chrome = has_paint(win_chrome);
    if has_drawer_scrim && !visible.contains(&drawer_scrim) {
        ctx.move_to_top(drawer_scrim);
    }
    if has_side_drawer {
        ctx.move_to_top(side_drawer);
    }
    if has_win_chrome {
        ctx.move_to_top(win_chrome);
        if has_side_drawer {
            ctx.set_sublayer(side_drawer, win_chrome);
        }
    }

    // Keep popovers together below the toast even when an Area raises itself on click.
    let popover_base = LayerId::new(Order::Tooltip, Id::new("m3e_layer_popover_base"));
    let popover_menu = M3eLayer::PopoverAndMenu.layer_id();
    let drag_overlay = M3eLayer::DragOverlay.layer_id();
    let toast = M3eLayer::Toast.layer_id();
    let tooltip_bubble = M3eLayer::TooltipBubble.layer_id();
    for id in visible.iter().copied().chain(std::iter::once(popover_menu)) {
        if id.order == Order::Tooltip
            && ![drag_overlay, toast, tooltip_bubble].contains(&id)
            && has_paint(id)
        {
            ctx.set_sublayer(popover_base, id);
        }
    }
    if has_paint(drag_overlay) {
        // egui preserves the previous order of raised layers. Raise stable anchors together
        // so a drag ghost, toast, or tooltip keeps its place even if its Area raised itself.
        for (key, layer) in [
            ("m3e_layer_drag_overlay_base", drag_overlay),
            ("m3e_layer_toast_base", toast),
            ("m3e_layer_tooltip_base", tooltip_bubble),
        ] {
            let base = LayerId::new(Order::Tooltip, Id::new(key));
            ctx.move_to_top(base);
            if has_paint(layer) {
                ctx.set_sublayer(base, layer);
            }
        }
    } else if has_paint(toast) {
        ctx.move_to_top(toast);
        if has_paint(tooltip_bubble) {
            ctx.set_sublayer(toast, tooltip_bubble);
        }
    } else if has_paint(tooltip_bubble) {
        ctx.move_to_top(tooltip_bubble);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Pos2, Rect, Shape, pos2, vec2};

    #[test]
    fn m3e_layer_stack_enforces_strict_monotonic_paint_order() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                // Paint every M3eLayer in REVERSE order to prove enforce_m3e_layer_stack repairs it.
                for (rev_idx, &layer) in M3eLayer::ALL.iter().rev().enumerate() {
                    let marker = Color32::from_rgb(
                        (M3eLayer::ALL.len() - 1 - rev_idx) as u8 + 10,
                        40,
                        80,
                    );
                    let r = Rect::from_min_size(pos2(20.0, 20.0), vec2(40.0, 40.0));
                    layer
                        .painter(ctx)
                        .rect_filled(r, egui::CornerRadius::ZERO, marker);
                }
                enforce_m3e_layer_stack(ctx);
            },
        );

        let mut observed_markers = Vec::new();
        for cs in &out.shapes {
            if let Shape::Rect(rs) = &cs.shape {
                if rs.fill.g() == 40 && rs.fill.b() == 80 && rs.fill.r() >= 10 {
                    observed_markers.push((rs.fill.r() - 10) as usize);
                }
            }
        }
        let expected: Vec<usize> = (0..M3eLayer::ALL.len()).collect();
        assert_eq!(
            observed_markers, expected,
            "painted shape order must match M3eLayer::ALL monotonically"
        );
    }

    #[test]
    fn a_raised_dynamic_menu_stays_below_the_toast_and_tooltip() {
        let ctx = Context::default();
        let menu = LayerId::new(Order::Tooltip, Id::new("test_menu"));
        let toast = M3eLayer::Toast.layer_id();
        let tooltip = M3eLayer::TooltipBubble.layer_id();
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(40.0, 40.0));
        let frame = ctx.run(egui::RawInput::default(), |ctx| {
            for (id, color) in [(toast, Color32::RED), (tooltip, Color32::GREEN), (menu, Color32::BLUE)] {
                ctx.layer_painter(id).rect_filled(rect, egui::CornerRadius::ZERO, color);
                ctx.move_to_top(id);
            }
            enforce_m3e_layer_stack(ctx);
        });
        let colors: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
            Shape::Rect(r) => Some(r.fill),
            _ => None,
        }).collect();
        assert_eq!(colors, [Color32::BLUE, Color32::RED, Color32::GREEN]);
    }

    #[test]
    fn mascot_hit_areas_stay_above_focus_sheet_and_playbar() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(40.0, 40.0));
        let hit0 = LayerId::new(Order::Middle, mascot_hit_id(0));
        let hit1 = LayerId::new(Order::Middle, mascot_hit_id(1));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            M3eLayer::FocusSheet
                .area()
                .fixed_pos(rect.min)
                .show(ctx, |ui| ui.allocate_exact_size(rect.size(), egui::Sense::click()));
            M3eLayer::Playbar
                .area()
                .fixed_pos(rect.min)
                .show(ctx, |ui| ui.allocate_exact_size(rect.size(), egui::Sense::click()));
            for tag in [0u8, 1u8] {
                M3eLayer::Mascot
                    .area_with(mascot_hit_id(tag))
                    .fixed_pos(rect.min)
                    .show(ctx, |ui| ui.allocate_exact_size(rect.size(), egui::Sense::click()));
            }
            // Paint FocusSheet & Playbar and raise them AFTER creating hitboxes.
            M3eLayer::FocusSheet
                .painter(ctx)
                .rect_filled(rect, egui::CornerRadius::ZERO, Color32::RED);
            M3eLayer::Playbar
                .painter(ctx)
                .rect_filled(rect, egui::CornerRadius::ZERO, Color32::GREEN);
            ctx.move_to_top(M3eLayer::FocusSheet.layer_id());
            ctx.move_to_top(M3eLayer::Playbar.layer_id());
            enforce_m3e_layer_stack(ctx);
        });
        let order = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
        let pos_of = |id: LayerId| order.iter().position(|x| *x == id);
        let focus_pos = pos_of(M3eLayer::FocusSheet.layer_id()).expect("focus layer");
        let play_pos = pos_of(M3eLayer::Playbar.layer_id()).expect("playbar layer");
        let hit0_pos = pos_of(hit0).expect("hit0 layer");
        let hit1_pos = pos_of(hit1).expect("hit1 layer");
        assert!(hit0_pos > focus_pos && hit0_pos > play_pos, "hit0 must sit above Focus & Playbar");
        assert!(hit1_pos > focus_pos && hit1_pos > play_pos, "hit1 must sit above Focus & Playbar");
    }
}
