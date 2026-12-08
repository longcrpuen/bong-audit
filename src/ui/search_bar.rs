use std::time::{Duration, Instant};

use egui::{Align, CornerRadius, Frame, Key, Layout, Margin, RichText, Sense, Stroke, vec2};

use crate::ui::theme::BongTheme;

pub const SEARCH_DEBOUNCE_MS: u64 = 180;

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

    let pill = Frame::new()
        .fill(theme.panel_fill(theme.surface_container_high))
        .corner_radius(CornerRadius::same(12))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(12, 2));

    let pill_resp = pill.show(ui, |ui| {
        ui.set_width(width);
        ui.set_height(20.0);
        ui.horizontal_centered(|ui| {
            // Vector magnifying glass icon (zero tofu glyphs).
            let (icon_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            let p = ui.painter();
            let c = icon_rect.center() + vec2(-1.0, -1.0);
            p.circle_stroke(c, 4.8, Stroke::new(1.6_f32, theme.on_surface_variant));
            p.line_segment(
                [c + vec2(3.4, 3.4), c + vec2(6.8, 6.8)],
                Stroke::new(1.6_f32, theme.on_surface_variant),
            );

            let edit_width = (width - 62.0).max(120.0);
            let edit_resp = ui.add_sized(
                vec2(edit_width, 20.0),
                egui::TextEdit::singleline(&mut state.query_input)
                    .id(egui::Id::new("bong_search_input"))
                    .frame(false)
                    .text_color(theme.on_surface)
                    .hint_text(
                        RichText::new("Tìm kiếm SoundCloud hoặc dán URL... (Ctrl+K)")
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
                        ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.0, theme.primary);
                } else if !state.query_input.is_empty() {
                    let (clr_rect, clr_resp) =
                        ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    let fg = if clr_resp.hovered() {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    if clr_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    crate::ui::icons::paint_close_icon(ui.painter(), clr_rect.center(), 9.0, fg);
                    if clr_resp.clicked() {
                        state.query_input.clear();
                        state.suggestions.clear();
                        state.suggestions_open = false;
                        state.suggestion_selected = None;
                        state.pending_suggest_query = None;
                    }
                }
            });
        });
    });

    if let Some(typed_at) = state.last_typed_at {
        if state.pending_suggest_query.is_some() {
            let elapsed = typed_at.elapsed();
            let debounce = Duration::from_millis(SEARCH_DEBOUNCE_MS);
            if elapsed < debounce {
                next_debounce_repaint = Some(debounce - elapsed);
            }
        }
    }

    let bar_rect = pill_resp.response.rect;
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
                                egui::FontId::proportional(13.5),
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
    fn search_bar_pill_fits_cleanly_inside_40px_top_bar() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut state = SearchBarState::default();
        let mut pill_height = 0.0_f32;

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("test_top_bar")
                    .exact_height(40.0)
                    .show(ctx, |ui| {
                        let resp = ui.horizontal(|ui| {
                            render_search_bar(ui, ctx, &theme, &mut state, false, 300.0)
                        });
                        pill_height = resp.response.rect.height();
                    });
            },
        );

        assert!(pill_height <= 26.0, "expected ~24px pill height, got {pill_height}");
    }
}
