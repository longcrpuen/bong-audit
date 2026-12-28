//! Shared top-right chrome for the main, edit, and Focus bars.

use bong::config::{AppLanguage, HotkeyAction, M3eConfig};
use egui::{
    Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, Response, Sense, Ui, UiBuilder,
    pos2, vec2,
};

use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::hotkeys::format_action_hotkey;
use crate::ui::i18n::{M3eTextKey, m3e_text, tr};
use crate::ui::state::WindowActions;

use super::color::M3ePalette;
use super::controls::m3e_state_layer_alpha;

pub(super) const BUTTON_SIZE: f32 = 32.0;
pub(super) const GAP: f32 = 6.0;
pub(super) const HEIGHT: f32 = 42.0;
pub(super) const SIDE_PAD: f32 = 14.0;
const PAD_X: i8 = 10;
const DIVIDER_W: f32 = 4.0;
const ICON_SIZE: f32 = 18.5;

#[derive(Clone, Copy)]
pub(super) enum TrailingAction {
    None,
    Settings { active: bool },
    MiniPlayer { enabled: bool },
}

pub(super) struct Chrome<'a> {
    pub lang: AppLanguage,
    pub config: &'a M3eConfig,
    pub studio_open: bool,
    pub trailing: TrailingAction,
    pub window_maximized: bool,
    pub window_fullscreen: bool,
}

pub(super) struct Actions {
    pub studio: Response,
    pub randomize: Response,
    pub trailing: Option<Response>,
}

/// Each leading slot contributes its width and the gap after it.
pub(super) fn bounds(bar: Rect, leading_width: f32, has_trailing_action: bool) -> Rect {
    let icon_count = if has_trailing_action { 7.0 } else { 6.0 };
    let width =
        2.0 * f32::from(PAD_X) + leading_width + icon_count * (BUTTON_SIZE + GAP) + DIVIDER_W;
    Rect::from_min_size(
        pos2(
            bar.right() - SIDE_PAD - width,
            bar.center().y - HEIGHT * 0.5,
        ),
        vec2(width, HEIGHT),
    )
}

impl Chrome<'_> {
    pub fn render(
        &self,
        ui: &mut Ui,
        rect: Rect,
        palette: &M3ePalette,
        window: &mut WindowActions,
        leading: impl FnOnce(&mut Ui),
    ) -> Actions {
        let mut island = ui.new_child(
            UiBuilder::new()
                .id_salt("m3e_action_island")
                .max_rect(rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        island.set_clip_rect(rect.intersect(ui.clip_rect()));
        Frame::new()
            .fill(unorm_tint(palette.surface_container_low, 0.88))
            .corner_radius(CornerRadius::same(21))
            .inner_margin(Margin::symmetric(PAD_X, 5))
            .show(&mut island, |ui| {
                ui.allocate_ui_with_layout(
                    vec2(rect.width() - 2.0 * f32::from(PAD_X), BUTTON_SIZE),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        leading(ui);
                        let studio = icon_button(ui, palette, IconKey::Tune, self.studio_open);
                        let studio_tip = format!(
                            "{} ({})",
                            m3e_text(self.lang, M3eTextKey::M3eSettings),
                            format_action_hotkey(
                                &self.config.hotkeys,
                                HotkeyAction::ToggleM3eStudio
                            ),
                        );
                        if !self.studio_open && !studio.clicked() {
                            studio.clone().on_hover_text(studio_tip);
                        }

                        let randomize =
                            icon_button(ui, palette, IconKey::Randomize, false).on_hover_text(
                                randomize_label(self.lang, self.config.sync_decor_random),
                            );
                        if randomize.clicked() {
                            ui.ctx().request_repaint();
                        }

                        let trailing = match self.trailing {
                            TrailingAction::None => None,
                            TrailingAction::Settings { active } => Some(
                                icon_button(ui, palette, IconKey::Gear, active).on_hover_text(
                                    format!(
                                        "{} ({})",
                                        tr(self.lang, "Cài đặt", "Settings"),
                                        format_action_hotkey(
                                            &self.config.hotkeys,
                                            HotkeyAction::OpenFullSettings
                                        ),
                                    ),
                                ),
                            ),
                            TrailingAction::MiniPlayer { enabled } => Some(
                                ui.add_enabled_ui(enabled, |ui| {
                                    icon_button(ui, palette, IconKey::MiniPlayer, false)
                                        .on_hover_text(tr(
                                            self.lang,
                                            "Trình phát thu nhỏ",
                                            "Mini Player",
                                        ))
                                })
                                .inner,
                            ),
                        };

                        let (divider, _) =
                            ui.allocate_exact_size(vec2(DIVIDER_W, 16.0), Sense::empty());
                        ui.painter().rect_filled(
                            Rect::from_center_size(divider.center(), vec2(1.0, divider.height())),
                            0.5,
                            unorm_tint(palette.outline_variant, 0.55),
                        );
                        for kind in WindowCtrlKind::ALL {
                            self.render_window_ctrl_button(ui, palette, kind, window);
                        }
                        Actions {
                            studio,
                            randomize,
                            trailing,
                        }
                    },
                )
                .inner
            })
            .inner
    }

    fn render_window_ctrl_button(
        &self,
        ui: &mut Ui,
        palette: &M3ePalette,
        kind: WindowCtrlKind,
        window: &mut WindowActions,
    ) {
        let (icon, label, action) = match kind {
            WindowCtrlKind::Fullscreen if self.window_fullscreen => (
                IconKey::FullscreenExit,
                tr(self.lang, "Thoát toàn màn hình", "Exit Fullscreen"),
                &mut window.toggle_fullscreen,
            ),
            WindowCtrlKind::Fullscreen => (
                IconKey::FullscreenEnter,
                tr(self.lang, "Toàn màn hình", "Fullscreen"),
                &mut window.toggle_fullscreen,
            ),
            WindowCtrlKind::Minimize => (
                IconKey::MinimizeWindow,
                tr(self.lang, "Thu nhỏ", "Minimize"),
                &mut window.minimize,
            ),
            WindowCtrlKind::Maximize if self.window_maximized => (
                IconKey::RestoreWindow,
                tr(self.lang, "Khôi phục", "Restore"),
                &mut window.toggle_maximize,
            ),
            WindowCtrlKind::Maximize => (
                IconKey::MaximizeWindow,
                tr(self.lang, "Phóng to", "Maximize"),
                &mut window.toggle_maximize,
            ),
            WindowCtrlKind::Close => (
                IconKey::Close,
                tr(self.lang, "Đóng", "Close"),
                &mut window.close,
            ),
        };
        *action |= icon_button(ui, palette, icon, false)
            .on_hover_text(label)
            .clicked();
    }
}

fn icon_button(ui: &mut Ui, palette: &M3ePalette, icon: IconKey, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON_SIZE, BUTTON_SIZE), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let (fill, ink) = if active {
        (palette.primary_container, palette.on_primary_container)
    } else {
        (palette.surface_container_high, palette.on_surface)
    };
    ui.painter().circle_filled(
        rect.center(),
        BUTTON_SIZE * 0.5,
        mix_rgb(fill, ink, m3e_state_layer_alpha(&response)),
    );
    vector::paint_icon(ui.painter(), icon, rect.center(), ICON_SIZE, ink);
    response
}

pub(super) fn edit_width(reveal: f32) -> f32 {
    if reveal > 0.01 {
        (BUTTON_SIZE + GAP) * reveal
    } else {
        0.0
    }
}

pub(super) fn render_edit_button(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    reveal: f32,
    enabled: bool,
) -> Option<Response> {
    if edit_width(reveal) == 0.0 {
        return None;
    }
    // Scale the trailing gap with the slot so the island can fully collapse.
    ui.spacing_mut().item_spacing.x = GAP * reveal;
    let (rect, allocation) =
        ui.allocate_exact_size(vec2(BUTTON_SIZE * reveal, BUTTON_SIZE), Sense::empty());
    ui.spacing_mut().item_spacing.x = GAP;
    let response = enabled.then(|| {
        ui.interact(rect, allocation.id.with("edit_and_pin"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(m3e_text(lang, M3eTextKey::EditAndPin))
    });
    let hover = response.as_ref().map_or(0.0, m3e_state_layer_alpha);
    ui.painter().circle_filled(
        rect.center(),
        BUTTON_SIZE * 0.5 * reveal,
        unorm_tint(
            mix_rgb(palette.surface_container_high, palette.on_surface, hover),
            reveal,
        ),
    );
    vector::paint_icon(
        ui.painter(),
        IconKey::BentoGrid,
        rect.center(),
        ICON_SIZE * reveal,
        unorm_tint(palette.on_surface, reveal),
    );
    response
}

fn randomize_label(lang: AppLanguage, synced: bool) -> &'static str {
    if synced {
        tr(
            lang,
            "Đổi nền & trang trí (Đồng bộ)",
            "Randomize Backdrop & Decor (Synced)",
        )
    } else {
        tr(lang, "Đổi bố cục nền", "Randomize Backdrop")
    }
}

#[derive(Clone, Copy)]
enum WindowCtrlKind {
    Fullscreen,
    Minimize,
    Maximize,
    Close,
}

impl WindowCtrlKind {
    const ALL: [Self; 4] = [
        Self::Fullscreen,
        Self::Minimize,
        Self::Maximize,
        Self::Close,
    ];
}
