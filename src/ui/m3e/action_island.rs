//! Shared top-right chrome for the main, edit, and Focus bars.

use bong::config::{AppLanguage, HotkeyAction, M3eConfig};
use egui::{
    Align, CursorIcon, Layout, Rect, Response, Sense, Ui, UiBuilder,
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
const PAD_X: f32 = 10.0;
const DIVIDER_W: f32 = 4.0;
const ICON_SIZE: f32 = 18.5;
const FIXED_WIDTH: f32 = 6.0 * (BUTTON_SIZE + GAP) + DIVIDER_W;

pub(super) struct Chrome<'a> {
    pub lang: AppLanguage,
    pub config: &'a M3eConfig,
    pub studio_open: bool,
    pub window_maximized: bool,
    pub window_fullscreen: bool,
}

pub(super) struct Actions {
    pub studio: Response,
    pub randomize: Response,
}

/// Each leading slot contributes its width and the gap after it.
pub(super) fn bounds(bar: Rect, leading_width: f32) -> Rect {
    let width = 2.0 * PAD_X + leading_width + FIXED_WIDTH;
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
        ui.set_min_size(rect.size());
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.painter()
            .rect_filled(rect, HEIGHT * 0.5, palette.surface_container_low);

        // Lay out the fixed buttons from the right edge so animation and pixel rounding
        // in the contextual slots cannot shift their positions.
        let fixed_rect = Rect::from_min_size(
            pos2(
                rect.right() - PAD_X - FIXED_WIDTH,
                rect.center().y - BUTTON_SIZE * 0.5,
            ),
            vec2(FIXED_WIDTH, BUTTON_SIZE),
        );
        let leading_rect = Rect::from_min_max(
            pos2(rect.left() + PAD_X, fixed_rect.top()),
            fixed_rect.left_bottom(),
        );
        if leading_rect.is_positive() {
            let mut slots = row(ui, "m3e_contextual_actions", leading_rect);
            leading(&mut slots);
        }

        let ui = &mut row(ui, "m3e_fixed_actions", fixed_rect);
        let studio = icon_button(ui, palette, IconKey::Tune, self.studio_open);
        if !self.studio_open && !studio.clicked() {
            studio.clone().on_hover_text(format!(
                "{} ({})",
                m3e_text(self.lang, M3eTextKey::M3eSettings),
                format_action_hotkey(&self.config.hotkeys, HotkeyAction::ToggleM3eStudio),
            ));
        }

        let randomize = icon_button(ui, palette, IconKey::Randomize, false)
            .on_hover_text(randomize_label(self.lang, self.config.sync_decor_random));

        let (divider, _) = ui.allocate_exact_size(vec2(DIVIDER_W, 16.0), Sense::empty());
        ui.painter().rect_filled(
            Rect::from_center_size(divider.center(), vec2(1.0, divider.height())),
            0.5,
            unorm_tint(palette.outline_variant, 0.55),
        );
        for kind in WindowCtrlKind::ALL {
            self.render_window_ctrl_button(ui, palette, kind, window);
        }
        Actions { studio, randomize }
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

fn row(ui: &mut Ui, salt: &str, rect: Rect) -> Ui {
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = GAP;
    row.set_clip_rect(ui.clip_rect().intersect(rect));
    row
}

pub(super) fn slot_width(reveal: f32) -> f32 {
    if reveal > 0.01 {
        (BUTTON_SIZE + GAP) * reveal
    } else {
        0.0
    }
}

pub(super) fn contextual_slot(
    ui: &mut Ui,
    id: IconKey,
    reveal: f32,
    enabled: bool,
) -> Option<(Rect, Option<Response>)> {
    if slot_width(reveal) == 0.0 {
        return None;
    }
    ui.spacing_mut().item_spacing.x = GAP * reveal;
    let (slot, _) = ui.allocate_exact_size(vec2(BUTTON_SIZE * reveal, BUTTON_SIZE), Sense::empty());
    ui.spacing_mut().item_spacing.x = GAP;
    let rect = Rect::from_center_size(slot.center(), vec2(slot.width(), slot.width()));
    let response = enabled.then(|| {
        ui.interact(slot, ui.id().with(id), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
    });
    Some((rect, response))
}

pub(super) fn contextual_icon(
    ui: &mut Ui,
    palette: &M3ePalette,
    icon: IconKey,
    reveal: f32,
    enabled: bool,
    active: bool,
) -> Option<Response> {
    let (rect, response) = contextual_slot(ui, icon, reveal, enabled)?;
    let (fill, ink) = if active {
        (palette.primary_container, palette.on_primary_container)
    } else {
        (palette.surface_container_high, palette.on_surface)
    };
    let hover = response.as_ref().map_or(0.0, m3e_state_layer_alpha);
    ui.painter().circle_filled(
        rect.center(),
        rect.width() * 0.5,
        unorm_tint(mix_rgb(fill, ink, hover), reveal),
    );
    vector::paint_icon(
        ui.painter(),
        icon,
        rect.center(),
        ICON_SIZE * reveal,
        unorm_tint(ink, reveal),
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
