use std::time::{Duration, Instant};

use egui::{
    Align, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, RichText, Sense, Shape, Stroke,
    UiBuilder, vec2,
};

use crate::ui::theme::BongTheme;

pub const SEARCH_DEBOUNCE_MS: u64 = 180;
pub const SEARCH_PILL_MIN_WIDTH: f32 = 360.0;
pub const SEARCH_PILL_MAX_WIDTH: f32 = 520.0;
pub const SEARCH_PILL_HEIGHT: f32 = 40.0;

#[derive(Default)]
pub struct SearchBarState {
    pub query_input: String,
    pub suggestions: Vec<String>,
    pub suggestions_open: bool,
    pub suggestion_selected: Option<usize>,
    pub suggest_gen: u64,
    pub last_typed_at: Option<Instant>,
    pub pending_suggest_query: Option<String>,
    pub focus_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchBarAction {
    None,
    SubmitQuery(String),
}

pub fn looks_like_soundcloud_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("https://soundcloud.com/")
        || lower.starts_with("http://soundcloud.com/")
        || lower.starts_with("https://on.soundcloud.com/")
        || lower.starts_with("https://m.soundcloud.com/")
}

pub fn render_search_bar(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &mut SearchBarState,
    is_searching: bool,
    width: f32,
) -> (SearchBarAction, Option<Duration>) {
    let mut action = SearchBarAction::None;
    let mut next_debounce_repaint: Option<Duration> = None;

    let pill_w = width.clamp(160.0, SEARCH_PILL_MAX_WIDTH);
    let where_bg = ui.painter().add(Shape::Noop);
    let (bar_rect, pill_resp) =
        ui.allocate_exact_size(vec2(pill_w, SEARCH_PILL_HEIGHT), Sense::click());
    if pill_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }

    let inner_rect = bar_rect.shrink2(vec2(16.0, 8.0));
    let mut pill_focused = false;
    let mut clear_clicked = false;

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;

            // Reserve icon rect and paint after focus check so focus can highlight it subtly.
            let (icon_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());

            let trailing_reserve = if is_searching || !state.query_input.is_empty() {
                34.0
            } else {
                6.0
            };
            let edit_width = (inner_rect.width() - 18.0 - 10.0 - trailing_reserve).max(96.0);
            let edit_resp = ui.add_sized(
                vec2(edit_width, 22.0),
                egui::TextEdit::singleline(&mut state.query_input)
                    .id(egui::Id::new("bong_search_input"))
                    .font(crate::ui::theme::regular(14.0))
                    .frame(false)
                    .text_color(theme.on_surface)
                    .hint_text(
                        RichText::new("Tìm kiếm SoundCloud hoặc dán URL... (Ctrl+K)")
                            .size(13.5)
                            .color(theme.on_surface_variant),
                    ),
            );

            if state.focus_requested {
                edit_resp.request_focus();
                state.focus_requested = false;
            }

            if edit_resp.changed() {
                state.suggestion_selected = None;
                let trimmed = state.query_input.trim().to_string();
                if trimmed.len() >= 2 && !looks_like_soundcloud_url(&trimmed) {
                    state.pending_suggest_query = Some(trimmed);
                    state.last_typed_at = Some(Instant::now());
                } else {
                    state.pending_suggest_query = None;
                    state.last_typed_at = None;
                    state.suggestions.clear();
                    state.suggestions_open = false;
                }
            }

            let has_focus = edit_resp.has_focus();
            pill_focused = has_focus;

            let icon_fg = if has_focus {
                theme.primary
            } else {
                theme.on_surface_variant
            };
            let p = ui.painter();
            let c = icon_rect.center() + vec2(-1.0, -1.0);
            p.circle_stroke(c, 5.4, Stroke::new(1.7_f32, icon_fg));
            p.line_segment(
                [c + vec2(3.8, 3.8), c + vec2(7.6, 7.6)],
                Stroke::new(1.7_f32, icon_fg),
            );

            if (has_focus || state.suggestions_open) && !state.suggestions.is_empty() {
                let mut down = false;
                let mut up = false;
                let mut esc = false;
                ctx.input_mut(|i| {
                    down = i.consume_key(egui::Modifiers::NONE, Key::ArrowDown);
                    up = i.consume_key(egui::Modifiers::NONE, Key::ArrowUp);
                    esc = i.consume_key(egui::Modifiers::NONE, Key::Escape);
                });
                if down {
                    state.suggestions_open = true;
                    state.suggestion_selected = Some(match state.suggestion_selected {
                        None => 0,
                        Some(idx) => (idx + 1) % state.suggestions.len(),
                    });
                } else if up {
                    state.suggestions_open = true;
                    state.suggestion_selected = Some(match state.suggestion_selected {
                        None | Some(0) => state.suggestions.len() - 1,
                        Some(idx) => idx - 1,
                    });
                } else if esc {
                    state.suggestions_open = false;
                    state.suggestion_selected = None;
                }
            } else if has_focus
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            {
                state.suggestions_open = false;
                edit_resp.surrender_focus();
            }

            let enter_pressed = (edit_resp.lost_focus() || has_focus)
                && ctx.input(|i| i.key_pressed(Key::Enter));
            if enter_pressed {
                let chosen = state
                    .suggestion_selected
                    .filter(|_| state.suggestions_open)
                    .and_then(|idx| state.suggestions.get(idx).cloned())
                    .unwrap_or_else(|| state.query_input.trim().to_string());
                if !chosen.is_empty() {
                    state.query_input = chosen.clone();
                    state.suggestions_open = false;
                    state.suggestion_selected = None;
                    state.pending_suggest_query = None;
                    action = SearchBarAction::SubmitQuery(chosen);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if is_searching {
                    let (dot_rect, _) =
                        ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 4.5, theme.primary);
                } else if !state.query_input.is_empty() {
                    let (clr_rect, clr_resp) =
                        ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    let hovered = clr_resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter().circle_filled(
                            clr_rect.center(),
                            12.0,
                            theme.secondary_container,
                        );
                    }
                    let fg = if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    crate::ui::icons::paint_close_icon(ui.painter(), clr_rect.center(), 10.0, fg);
                    if clr_resp.clicked() {
                        clear_clicked = true;
                        state.query_input.clear();
                        state.suggestions.clear();
                        state.suggestions_open = false;
                        state.suggestion_selected = None;
                        state.pending_suggest_query = None;
                    }
                }
            });

            if pill_resp.clicked() && !clear_clicked {
                edit_resp.request_focus();
            }
        },
    );

    let pill_fill = if theme.glass_on {
        if theme.is_light {
            egui::Color32::from_black_alpha(if pill_focused || pill_resp.hovered() { 26 } else { 15 })
        } else {
            egui::Color32::from_white_alpha(if pill_focused || pill_resp.hovered() { 31 } else { 20 })
        }
    } else if pill_focused || pill_resp.hovered() {
        theme.surface_container_highest
    } else {
        theme.surface_container_high
    };
    let search_r = CornerRadius::same(theme.classic.search_radius);
    let border_alpha = theme.classic.search_border_alpha.max(if theme.glass_on { 0.09 } else { 0.0 });
    let border_stroke = if border_alpha > 0.0 {
        Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(border_alpha))
    } else {
        Stroke::NONE
    };
    ui.painter().set(
        where_bg,
        egui::epaint::RectShape::new(
            bar_rect,
            search_r,
            pill_fill,
            border_stroke,
            egui::StrokeKind::Inside,
        ),
    );

    if let Some(typed_at) = state.last_typed_at {
        if state.pending_suggest_query.is_some() {
            let elapsed = typed_at.elapsed();
            let debounce = Duration::from_millis(SEARCH_DEBOUNCE_MS);
            if elapsed < debounce {
                next_debounce_repaint = Some(debounce - elapsed);
            }
        }
    }

    if state.suggestions_open && !state.suggestions.is_empty() {
        let popup_pos = egui::pos2(bar_rect.left(), bar_rect.bottom() + 6.0);
        let popup_width = bar_rect.width();
        let items = state.suggestions.clone();
        let area_resp = egui::Area::new(egui::Id::new("bong_search_suggestions_dropdown"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_pos)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme.surface_container_high)
                    .corner_radius(CornerRadius::same(16))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width((popup_width - 12.0).max(180.0));
                        for (idx, item) in items.iter().enumerate() {
                            let is_selected = state.suggestion_selected == Some(idx);
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 30.0),
                                Sense::click(),
                            );
                            if is_selected || row_resp.hovered() {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(10),
                                    theme.secondary_container,
                                );
                            }
                            let text_pos = egui::pos2(row_rect.left() + 12.0, row_rect.center().y);
                            ui.painter().text(
                                text_pos,
                                egui::Align2::LEFT_CENTER,
                                item,
                                crate::ui::theme::regular(13.5),
                                if is_selected {
                                    theme.primary
                                } else {
                                    theme.on_surface
                                },
                            );
                            if row_resp.clicked() {
                                state.query_input = item.clone();
                                state.suggestions_open = false;
                                state.suggestion_selected = None;
                                state.pending_suggest_query = None;
                                action = SearchBarAction::SubmitQuery(item.clone());
                            }
                        }
                    });
            });

        let clicked_outside = ctx.input(|i| {
            if !i.pointer.any_pressed() {
                return false;
            }
            if let Some(pos) = i.pointer.interact_pos() {
                !bar_rect.contains(pos) && !area_resp.response.rect.contains(pos)
            } else {
                true
            }
        });
        if clicked_outside {
            state.suggestions_open = false;
            state.suggestion_selected = None;
        }
    }

    (action, next_debounce_repaint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn search_bar_pill_matches_ytm_rs_40px_proportions_inside_58px_header() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut state = SearchBarState::default();
        let mut rail_expanded = true;
        let mut active = crate::ui::NavDestination::Home;
        let mut mascot_slots = crate::ui::MascotSlots::default();
        let mut win_actions = crate::ui::WindowActions::default();

        for win_w in [860.0_f32, 1160.0_f32] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(win_w, 600.0));
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = crate::ui::shell::render_nav_rail(
                            ctx,
                            &theme,
                            200.0,
                            &mut rail_expanded,
                            &mut active,
                            &mut mascot_slots,
                            &mut win_actions,
                        );
                        let mut central_rect = screen;
                        egui::CentralPanel::default().show(ctx, |ui| {
                            central_rect = ui.max_rect();
                        });
                        let _ = crate::ui::shell::render_floating_search_header(
                            ctx,
                            &theme,
                            central_rect,
                            &mut state,
                            false,
                            &mut win_actions,
                        );
                        crate::ui::shell::render_window_controls(
                            ctx,
                            &theme,
                            false,
                            &mut win_actions,
                        );
                    },
                );
            }

            let pill_rect = out
                .shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r)
                        if r.corner_radius == CornerRadius::same(theme.classic.search_radius)
                            && r.rect.width() >= SEARCH_PILL_MIN_WIDTH - 1.0 =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .expect("search pill with 20px full-pill radius must be emitted");

            assert!(
                (39.5..=40.5).contains(&pill_rect.height()),
                "expected 40px pill height inside 58px header, got {}",
                pill_rect.height()
            );
            assert!(
                (SEARCH_PILL_MIN_WIDTH - 0.5..=SEARCH_PILL_MAX_WIDTH + 0.5)
                    .contains(&pill_rect.width()),
                "expected pill width in 360..=520px at win_w={win_w}, got {}",
                pill_rect.width()
            );
            assert!(
                pill_rect.top() >= 8.0 && pill_rect.bottom() <= 50.0,
                "expected vertical breathing room inside 58px header, got {pill_rect:?}"
            );
            assert!(
                pill_rect.left() >= 216.0,
                "expected clear separation from 200px left Nav Rail, got left={}",
                pill_rect.left()
            );
            assert!(
                pill_rect.right() <= win_w - 120.0,
                "expected clear separation from right ytm-rs window notch, got right={} at win_w={win_w}",
                pill_rect.right()
            );
        }
    }
}
