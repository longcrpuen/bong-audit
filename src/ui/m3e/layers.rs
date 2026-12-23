//! Centralized Z-Order Registry for all Material 3 Expressive (M3E) layers.
//!
//! Every surface, overlay, drawer, window chrome, popover, and tooltip in `src/ui/m3e/`
//! MUST obtain its `LayerId`, `Area`, or `Painter` from `M3eLayer` and call
//! `enforce_m3e_layer_stack(ctx)` once per frame.

use egui::{Context, Id, LayerId, Order, Painter};

/// Single source-of-truth layer stack in strictly ascending z-order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum M3eLayer {
    Backdrop,
    ContentPanels,
    FloatingPlaybar,
    FocusSheet,
    FocusPlaybar,
    DrawerScrim,
    SideDrawer,
    WindowChrome,
    PopoverAndMenu,
    TooltipBubble,
}

impl M3eLayer {
    /// All M3E layers in strictly ascending paint order (bottommost -> topmost).
    pub const ALL: [Self; 10] = [
        Self::Backdrop,
        Self::ContentPanels,
        Self::FloatingPlaybar,
        Self::FocusSheet,
        Self::FocusPlaybar,
        Self::DrawerScrim,
        Self::SideDrawer,
        Self::WindowChrome,
        Self::PopoverAndMenu,
        Self::TooltipBubble,
    ];

    #[inline]
    pub const fn order(self) -> Order {
        match self {
            Self::Backdrop | Self::ContentPanels => Order::Background,
            Self::FloatingPlaybar | Self::FocusSheet | Self::FocusPlaybar => Order::Middle,
            Self::DrawerScrim | Self::SideDrawer | Self::WindowChrome => Order::Foreground,
            Self::PopoverAndMenu | Self::TooltipBubble => Order::Tooltip,
        }
    }

    #[inline]
    pub fn id(self) -> Id {
        let key = match self {
            Self::Backdrop => "m3e_layer_backdrop",
            Self::ContentPanels => "m3e_layer_content_panels",
            Self::FloatingPlaybar => "m3e_layer_floating_playbar",
            Self::FocusSheet => "m3e_layer_focus_sheet",
            Self::FocusPlaybar => "m3e_layer_focus_playbar",
            Self::DrawerScrim => "m3e_layer_drawer_scrim",
            Self::SideDrawer => "m3e_layer_side_drawer",
            Self::WindowChrome => "m3e_layer_window_chrome",
            Self::PopoverAndMenu => "m3e_layer_popover_and_menu",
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

    #[inline]
    pub fn area_with(self, id: Id) -> egui::Area {
        egui::Area::new(id).order(self.order())
    }

    #[inline]
    pub fn painter(self, ctx: &Context) -> Painter {
        ctx.layer_painter(self.layer_id())
    }
}

/// Deterministically enforces the exact ascending M3E paint order within each `egui::Order`
/// bucket (`Background`, `Middle`, `Foreground`, `Tooltip`).
///
/// Only promotes layers that actually painted shapes in the current frame so closed drawers or
/// sheets never stay artificially marked visible:
/// - `Order::Background`: `Backdrop` < `ContentPanels` < active egui panels
/// - `Order::Middle`: `FloatingPlaybar` < `FocusSheet` < `FocusPlaybar`
/// - `Order::Foreground`: `DrawerScrim` < `SideDrawer` < `WindowChrome`
/// - `Order::Tooltip`: `PopoverAndMenu` (and dynamic `area_with` menus) < `TooltipBubble`
pub fn enforce_m3e_layer_stack(ctx: &Context) {
    let has_paint = |id: LayerId| ctx.graphics(|g| g.get(id).is_some_and(|l| !l.is_empty()));
    let visible = ctx.memory(|m| m.areas().visible_layer_ids());

    let bg_backdrop = M3eLayer::Backdrop.layer_id();
    let bg_panels = M3eLayer::ContentPanels.layer_id();
    let extra_bg_panels: Vec<LayerId> = visible
        .iter()
        .copied()
        .filter(|id| {
            id.order == Order::Background
                && *id != bg_backdrop
                && *id != bg_panels
                && has_paint(*id)
        })
        .collect();

    // Background: keep Backdrop at bottom; promote ContentPanels + active egui panels above it.
    let panels_painted = has_paint(bg_panels);
    if panels_painted {
        ctx.move_to_top(bg_panels);
    }
    for panel in extra_bg_panels {
        ctx.move_to_top(panel);
        if panels_painted {
            ctx.set_sublayer(bg_panels, panel);
        }
    }

    // Middle: FloatingPlaybar (bottom) < FocusSheet < FocusPlaybar.
    let floating_playbar = M3eLayer::FloatingPlaybar.layer_id();
    let focus_sheet = M3eLayer::FocusSheet.layer_id();
    let focus_playbar = M3eLayer::FocusPlaybar.layer_id();
    let has_floating_playbar = has_paint(floating_playbar);
    let has_focus_sheet = has_paint(focus_sheet);
    let has_focus_playbar = has_paint(focus_playbar);
    if has_floating_playbar && !visible.contains(&floating_playbar) {
        ctx.move_to_top(floating_playbar);
    }
    if has_focus_sheet {
        ctx.move_to_top(focus_sheet);
    }
    if has_focus_playbar {
        ctx.move_to_top(focus_playbar);
        if has_focus_sheet {
            ctx.set_sublayer(focus_sheet, focus_playbar);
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

    // Tooltip: PopoverAndMenu + dynamic popovers (bottom) < TooltipBubble (top).
    let popover_menu = M3eLayer::PopoverAndMenu.layer_id();
    let tooltip_bubble = M3eLayer::TooltipBubble.layer_id();
    if has_paint(popover_menu) && !visible.contains(&popover_menu) {
        ctx.move_to_top(popover_menu);
    }
    if has_paint(tooltip_bubble) {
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
}
