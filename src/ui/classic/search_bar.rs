use std::time::{Duration, Instant};

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, RichText, Sense, Shape,
    Stroke, UiBuilder, vec2,
};

use crate::ui::classic::preset::{PageBg, paint_frosted_glass};
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink, unorm_tint, unorm_white};
use crate::ui::state::{
    SEARCH_DEBOUNCE_MS, SearchBarAction, SearchBarState, looks_like_soundcloud_url,
};

pub const SEARCH_PILL_MIN_WIDTH: f32 = 360.0;
pub const SEARCH_PILL_MAX_WIDTH: f32 = 520.0;
pub const SEARCH_PILL_HEIGHT: f32 = 40.0;

/// Returns `true` only when the search pill actually needs its own Kawase blur pass:
/// skips Light Mode, disabled glass, headers that already ran a top-bar glass pass (Clarity double-blur),
/// and static `PageBg::Solid` / `flat_bg` pages at scroll `0.0` with nothing scrolling behind the pill.
pub fn should_paint_search_glass(
    theme: &BongTheme,
    page_scrolled: f32,
    top_bar_frosted: bool,
) -> bool {
    if !theme.glass_on || theme.is_light || theme.classic.search_glass.is_none() {
        return false;
    }
    if top_bar_frosted {
        return false;
    }
    if (matches!(theme.classic.page_bg, PageBg::Solid) || theme.flat_bg) && page_scrolled <= 0.5 {
        return false;
    }
    true
}

#[cfg(test)]
pub fn render_search_bar(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &mut SearchBarState,
    is_searching: bool,
    width: f32,
) -> (SearchBarAction, Option<Duration>) {
    render_search_bar_ex(ui, ctx, theme, state, is_searching, width, true)
}

pub fn render_search_bar_ex(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &mut SearchBarState,
    is_searching: bool,
    width: f32,
    allow_search_glass: bool,
) -> (SearchBarAction, Option<Duration>) {
    let mut action = SearchBarAction::None;
    let mut next_debounce_repaint: Option<Duration> = None;

    let max_w = theme.classic.search_max_px.max(SEARCH_PILL_MAX_WIDTH);
    let pill_w = width.clamp(160.0, max_w);
    let (bar_rect, pill_resp) =
        ui.allocate_exact_size(vec2(pill_w, SEARCH_PILL_HEIGHT), Sense::click());
    if allow_search_glass {
        if let Some(glass) = theme
            .classic
            .search_glass
            .filter(|_| theme.glass_on && !theme.is_light)
        {
            paint_frosted_glass(
                ui.painter(),
                bar_rect,
                f32::from(theme.classic.search_radius),
                glass,
                1.0,
            );
        }
    }
    let where_bg = ui.painter().add(Shape::Noop);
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
                    .font(theme.regular(14.0))
                    .frame(false)
                    .text_color(theme.on_surface)
                    .hint_text(
                        RichText::new("Tìm kiếm SoundCloud hoặc dán URL... (Ctrl+K)")
                            .font(theme.regular(13.5))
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
            vector::paint_icon(ui.painter(), IconKey::Search, icon_rect.center(), 17.0, icon_fg);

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
                        ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                    let hovered = clr_resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter().circle_filled(
                            clr_rect.center(),
                            14.0,
                            theme.secondary_container,
                        );
                    }
                    let fg = if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    crate::ui::classic::icons::paint_close_icon(
                        ui.painter(),
                        clr_rect.center(),
                        14.0,
                        fg,
                    );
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

    let pill_fill = if let Some(a) = theme.classic.search_alpha {
        if a <= 0.001 {
            Color32::TRANSPARENT
        } else if let Some(dark_col) = theme.classic.search_color {
            if theme.is_light {
                unorm_black(if pill_focused || pill_resp.hovered() {
                    0.10
                } else {
                    0.06
                })
            } else {
                let eff = if pill_focused || pill_resp.hovered() {
                    (a + 0.05).min(1.0)
                } else {
                    a
                };
                unorm_tint(dark_col, eff)
            }
        } else {
            let eff = if pill_focused || pill_resp.hovered() {
                (a + 0.04).min(1.0)
            } else {
                a
            };
            unorm_ink(theme.is_light, eff)
        }
    } else if theme.glass_on {
        if theme.is_light {
            unorm_black(if pill_focused || pill_resp.hovered() { 0.10 } else { 0.06 })
        } else {
            unorm_white(if pill_focused || pill_resp.hovered() { 0.12 } else { 0.08 })
        }
    } else if pill_focused || pill_resp.hovered() {
        theme.surface_container_highest
    } else {
        theme.surface_container_high
    };
    let search_r = CornerRadius::same(theme.classic.search_radius);
    let border_stroke = if theme.classic.search_border_alpha > 0.0 {
        Stroke::new(
            1.0_f32,
            unorm_ink(theme.is_light, theme.classic.search_border_alpha),
        )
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
        let drop_id = egui::Id::new("bong_search_suggestions_dropdown");
        let drop_r = if theme.classic.search_drop_alpha.is_some() {
            theme.classic.menu_radius
        } else {
            16
        };
        let area_resp = egui::Area::new(drop_id)
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(popup_pos)
            .show(ctx, |ui| {
                if let (Some(glass), Some(prev_rect)) = (
                    theme
                        .classic
                        .search_drop_glass
                        .filter(|_| theme.glass_on && !theme.is_light),
                    ui.ctx().memory(|m| m.area_rect(drop_id)),
                ) {
                    paint_frosted_glass(ui.painter(), prev_rect, f32::from(drop_r), glass, 1.0);
                }
                let drop_fill = theme
                    .classic
                    .search_drop_alpha
                    .filter(|_| !theme.is_light && theme.glass_on)
                    .map_or_else(|| theme.menu_fill(), |drop_a| unorm_tint(theme.menu_fill(), drop_a));
                Frame::new()
                    .fill(drop_fill)
                    .corner_radius(CornerRadius::same(drop_r))
                    .stroke(theme.menu_stroke())
                    .shadow(if theme.is_light {
                        egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: unorm_black(0.14),
                        }
                    } else {
                        egui::epaint::Shadow::NONE
                    })
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width((popup_width - 12.0).max(180.0));
                        for (idx, item) in items.iter().enumerate() {
                            let is_selected = state.suggestion_selected == Some(idx);
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 30.0),
                                Sense::click(),
                            );
                            let row_hov = is_selected || row_resp.hovered();
                            if row_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let mh = anim_bool_timed(
                                ui.ctx(),
                                row_resp.id.with("mh"),
                                row_hov,
                                theme.scaled_anim_secs(0.12),
                            );
                            if mh > 0.004 {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(10),
                                    unorm_ink(theme.is_light, theme.classic.menu_look.hover_alpha * mh),
                                );
                            }
                            let slide = theme.classic.menu_look.item_slide * mh;
                            let text_pos =
                                egui::pos2(row_rect.left() + 12.0 + slide, row_rect.center().y);
                            ui.painter().text(
                                text_pos,
                                egui::Align2::LEFT_CENTER,
                                item,
                                theme.body_font(13.5),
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
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn search_bar_pill_has_zero_border_by_default_and_matches_40px_height() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut state = SearchBarState::default();

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 600.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::top("test_header_58")
                    .exact_height(58.0)
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let (act, deb) = render_search_bar(ui, ctx, &theme, &mut state, false, 440.0);
                            assert_eq!(act, SearchBarAction::None);
                            assert!(deb.is_none());
                        });
                    });
            },
        );

        let pill = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.height() - SEARCH_PILL_HEIGHT).abs() < 0.5
                        && (r.rect.width() - 440.0).abs() < 0.5 =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("search bar pill rect");
        assert_eq!(pill.stroke, Stroke::NONE);
        assert_eq!(pill.fill, unorm_white(0.10));
    }

    #[test]
    fn clarity_search_bar_allows_700px_and_tints_dark_without_light_mode_bleed() {
        use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};

        let dark_col = Color32::from_rgb(0x0E, 0x0E, 0x12);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 600.0));
        let run_bar = |ctx: &egui::Context, theme: &BongTheme, state: &mut SearchBarState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::top("test_clarity_header")
                        .exact_height(58.0)
                        .show_separator_line(false)
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                let _ = render_search_bar(ui, ctx, theme, state, false, 760.0);
                            });
                        });
                },
            )
        };

        let dark_ctx = egui::Context::default();
        configure_vietnamese_fonts(&dark_ctx);
        let dark_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        dark_theme.apply(&dark_ctx);
        let mut dark_state = SearchBarState::default();
        let _ = run_bar(&dark_ctx, &dark_theme, &mut dark_state);
        dark_state.suggestions = vec!["Lo-fi chill".to_owned(), "Synthwave".to_owned()];
        dark_state.suggestions_open = true;
        let _ = run_bar(&dark_ctx, &dark_theme, &mut dark_state);
        let dark_out = run_bar(&dark_ctx, &dark_theme, &mut dark_state);

        let glass_idx = dark_out
            .shapes
            .iter()
            .position(|cs| matches!(&cs.shape, egui::Shape::Callback(_)))
            .expect("Clarity dark search bar frosted glass callback");
        let (pill_idx, dark_pill) = dark_out
            .shapes
            .iter()
            .enumerate()
            .find_map(|(i, cs)| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.height() - SEARCH_PILL_HEIGHT).abs() < 0.5
                        && (r.rect.width() - 700.0).abs() < 0.5 =>
                {
                    Some((i, r))
                }
                _ => None,
            })
            .expect("Clarity dark 700px search pill");
        assert!(glass_idx < pill_idx, "frosted glass must paint behind pill fill");
        assert_eq!(dark_pill.fill, unorm_tint(dark_col, 0.55));
        assert_eq!(dark_pill.stroke, Stroke::new(1.0_f32, unorm_white(0.08)));

        let dark_drop = dark_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(14) && r.stroke != Stroke::NONE =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("Clarity dark 14px search dropdown");
        assert_eq!(dark_drop.fill, unorm_tint(dark_col, 0.55));
        assert_eq!(dark_drop.stroke, Stroke::new(1.0_f32, unorm_white(0.08)));

        let light_ctx = egui::Context::default();
        configure_vietnamese_fonts(&light_ctx);
        let light_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Light,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            true,
        );
        light_theme.apply(&light_ctx);
        let mut light_state = SearchBarState::default();
        let _ = run_bar(&light_ctx, &light_theme, &mut light_state);
        light_state.suggestions = vec!["Lo-fi chill".to_owned(), "Synthwave".to_owned()];
        light_state.suggestions_open = true;
        let _ = run_bar(&light_ctx, &light_theme, &mut light_state);
        let light_out = run_bar(&light_ctx, &light_theme, &mut light_state);

        assert!(
            !light_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, egui::Shape::Callback(_))),
            "Light Mode must not emit dark frosted glass callbacks"
        );
        let light_pill = light_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.height() - SEARCH_PILL_HEIGHT).abs() < 0.5
                        && (r.rect.width() - 700.0).abs() < 0.5 =>
                {
                    Some(r)
                }
                _ => None,
            })
            .expect("Clarity light 700px search pill");
        assert_eq!(light_pill.fill, unorm_black(0.06));
        assert_eq!(light_pill.stroke, Stroke::new(1.0_f32, unorm_black(0.08)));

        fn collect_rects<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::epaint::RectShape>) {
            match shape {
                egui::Shape::Rect(r) => out.push(r),
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_rects(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut light_rects = Vec::new();
        for cs in &light_out.shapes {
            collect_rects(&cs.shape, &mut light_rects);
        }

        let light_drop = light_rects
            .iter()
            .copied()
            .find(|r| r.corner_radius == CornerRadius::same(14) && r.stroke != Stroke::NONE)
            .expect("Clarity light 14px search dropdown");
        assert_eq!(light_drop.fill, Color32::WHITE);
        assert_eq!(light_drop.stroke, Stroke::new(1.0_f32, unorm_black(0.08)));

        let dark_tint = unorm_tint(dark_col, 0.55);
        assert!(
            !light_rects
                .iter()
                .any(|r| r.fill == dark_tint || r.fill == dark_col),
            "Light Mode must have zero #0e0e12 dark bleed"
        );
    }
}
