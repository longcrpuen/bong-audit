use bong::audio::{AudioState, ProcessMemoryMb};
use bong::models::CrossfadeStyle;
use egui::{Align, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke, vec2};

use crate::ui::arrive;
use crate::ui::icons;
use crate::ui::player_bar::paint_slim_slider;
use crate::ui::theme::{BongTheme, ThemePreset, display_font_id};
use crate::ui::track_row::ViewsActions;

const GROUP_GAP_Y: f32 = 2.0;
const COLUMN_GAP_X: f32 = 16.0;

/// M3E grouped-list corner radius (`20px` outer corners, `4px` inner corners).
pub fn m3e_group_corner_radius(idx: usize, count: usize) -> CornerRadius {
    if count <= 1 {
        CornerRadius::same(20)
    } else if idx == 0 {
        CornerRadius {
            nw: 20,
            ne: 20,
            sw: 4,
            se: 4,
        }
    } else if idx + 1 >= count {
        CornerRadius {
            nw: 4,
            ne: 4,
            sw: 20,
            se: 20,
        }
    } else {
        CornerRadius::same(4)
    }
}

pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    wallpaper_input_buf: &mut String,
) -> ViewsActions {
    let mut actions = ViewsActions::default();

    egui::ScrollArea::vertical()
        .id_salt("bong_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new("Cài đặt")
                    .font(display_font_id(24.0))
                    .color(theme.on_surface),
            );
            ui.add_space(10.0);

            let avail_w = ui.available_width();
            let two_cols = avail_w >= 720.0;
            let settings_since = arrive::group(ui, "settings_cards");

            if two_cols {
                let col_w = ((avail_w - COLUMN_GAP_X) * 0.5).max(260.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_audio_column(ui, theme, state, settings_since, &mut actions);
                        },
                    );
                    ui.add_space(COLUMN_GAP_X);
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_appearance_and_system_column(
                                ui,
                                theme,
                                state,
                                ram,
                                gpu_adapter_name,
                                wallpaper_input_buf,
                                settings_since,
                                &mut actions,
                            );
                        },
                    );
                });
            } else {
                render_audio_column(ui, theme, state, settings_since, &mut actions);
                ui.add_space(16.0);
                render_appearance_and_system_column(
                    ui,
                    theme,
                    state,
                    ram,
                    gpu_adapter_name,
                    wallpaper_input_buf,
                    settings_since,
                    &mut actions,
                );
            }
        });

    actions
}

fn render_audio_column(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    settings_since: Option<f64>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new("Âm thanh & Phát lại")
            .font(display_font_id(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    let count = 3;

    // 1. Auto-Mix duration (0..=8000 ms)
    arrive::item(ui, settings_since, 0, 14.0, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(0, count), |ui| {
            ui.label(
                RichText::new("Auto-Mix mặc định")
                    .strong()
                    .size(14.0)
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new("Thời lượng chồng âm giữa hai bài hát (0 - 8000 ms).")
                    .size(12.0)
                    .color(theme.on_surface_variant),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut xfade_f = state.crossfade_ms.min(8_000) as f32;
                let slider_w = (ui.available_width() - 78.0).clamp(110.0, 260.0);
                if paint_slim_slider(
                    ui,
                    egui::Id::new("bong_settings_xfade_slider"),
                    &mut xfade_f,
                    0.0..=8000.0,
                    slider_w,
                    theme,
                )
                .changed()
                {
                    actions.set_crossfade_ms = Some(xfade_f.round() as u32);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} ms", xfade_f.round() as u32))
                            .monospace()
                            .size(12.5)
                            .color(theme.primary),
                    );
                });
            });
        });
    });
    ui.add_space(GROUP_GAP_Y);

    // 2. CrossfadeStyle selector (Linear, Smooth, BassSwap)
    arrive::item(ui, settings_since, 1, 14.0, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(1, count), |ui| {
            ui.label(
                RichText::new("Kiểu chuyển tiếp (CrossfadeStyle)")
                    .strong()
                    .size(14.0)
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new("Chọn đường cong gain & bộ lọc tần số khi chuyển bài tự động.")
                    .size(12.0)
                    .color(theme.on_surface_variant),
            );
            ui.add_space(6.0);

            let styles = [
                (CrossfadeStyle::Linear, "Linear", "Tuyến tính"),
                (CrossfadeStyle::Smooth, "Smooth", "Cos/Sin êm"),
                (CrossfadeStyle::BassSwap, "BassSwap", "DJ LR4 230 Hz"),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (style, title, hint) in styles {
                    let selected = state.crossfade_style == style;
                    let fill = if selected {
                        theme.primary_container
                    } else {
                        theme.surface_container_high
                    };
                    let fg = if selected {
                        theme.on_primary_container
                    } else {
                        theme.on_surface
                    };
                    let sub_fg = if selected {
                        theme.on_primary_container.gamma_multiply(0.85)
                    } else {
                        theme.on_surface_variant
                    };

                    let desired = vec2(112.0, 44.0);
                    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
                    let hovered = resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let bg = if selected {
                        if hovered {
                            fill.linear_multiply(1.08)
                        } else {
                            fill
                        }
                    } else if hovered {
                        theme.secondary_container
                    } else {
                        fill
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(14), bg);
                    ui.painter().text(
                        rect.center() + vec2(0.0, -7.0),
                        egui::Align2::CENTER_CENTER,
                        title,
                        egui::FontId::proportional(13.0),
                        fg,
                    );
                    ui.painter().text(
                        rect.center() + vec2(0.0, 9.0),
                        egui::Align2::CENTER_CENTER,
                        hint,
                        egui::FontId::proportional(10.5),
                        sub_fg,
                    );
                    if resp.clicked() && !selected {
                        actions.set_crossfade_style = Some(style);
                    }
                }
            });
        });
    });
    ui.add_space(GROUP_GAP_Y);

    // 3. Master volume + Auto-Vibe toggle
    arrive::item(ui, settings_since, 2, 14.0, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(2, count), |ui| {
            ui.label(
                RichText::new("Âm lượng tổng")
                    .strong()
                    .size(14.0)
                    .color(theme.on_surface),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let mut vol = (state.volume * 100.0).round();
                let slider_w = (ui.available_width() - 62.0).clamp(110.0, 260.0);
                if paint_slim_slider(
                    ui,
                    egui::Id::new("bong_settings_vol_slider"),
                    &mut vol,
                    0.0..=100.0,
                    slider_w,
                    theme,
                )
                .changed()
                {
                    actions.set_volume = Some((vol / 100.0).clamp(0.0, 1.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{vol:.0}%"))
                            .monospace()
                            .size(12.5)
                            .color(theme.on_surface),
                    );
                });
            });

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width((ui.available_width() - 110.0).max(120.0));
                    ui.label(
                        RichText::new("Auto-Vibe")
                            .strong()
                            .size(13.5)
                            .color(theme.on_surface),
                    );
                    ui.label(
                        RichText::new("Tự động nối bài liên quan khi sắp hết hàng đợi.")
                            .size(11.5)
                            .color(theme.on_surface_variant),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let vibe_on = state.auto_radio_enabled;
                    let vibe_bg = if vibe_on {
                        theme.primary_container
                    } else {
                        theme.surface_container_high
                    };
                    let vibe_hover = if vibe_on {
                        theme.primary_container.linear_multiply(1.1)
                    } else {
                        theme.secondary_container
                    };
                    let vibe_fg = if vibe_on {
                        theme.on_primary_container
                    } else {
                        theme.on_surface_variant
                    };
                    if icons::pill_icon_button(
                        ui,
                        if vibe_on { "Đang bật" } else { "Đang tắt" },
                        12.0,
                        vibe_bg,
                        vibe_hover,
                        vibe_fg,
                        12.0,
                        |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 12.0, fg),
                    )
                    .clicked()
                    {
                        actions.set_auto_radio_enabled = Some(!vibe_on);
                    }
                });
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_appearance_and_system_column(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    wallpaper_input_buf: &mut String,
    settings_since: Option<f64>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new("Giao diện & Hệ thống")
            .font(display_font_id(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    let count = 2;

    // 1. Theme Preset selector + Linux Rice Wallpaper controls
    arrive::item(ui, settings_since, 3, 14.0, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(0, count), |ui| {
            ui.label(
                RichText::new("Chủ đề M3E Expressive")
                    .strong()
                    .size(14.0)
                    .color(theme.on_surface),
            );
            ui.add_space(6.0);

            for (idx, preset) in ThemePreset::ALL.iter().copied().enumerate() {
                let selected = theme.preset == preset;
                let preview = if selected {
                    *theme
                } else {
                    BongTheme::from_preset(preset)
                };

                let row_w = ui.available_width();
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(vec2(row_w, 56.0), Sense::click());
                let hovered = row_resp.hovered();
                if hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }

                let row_fill = if selected {
                    theme.primary_container
                } else if hovered {
                    theme.secondary_container
                } else {
                    theme.surface_container_high
                };
                ui.painter()
                    .rect_filled(row_rect, CornerRadius::same(14), row_fill);

                // Live 3-swatch tonal preview
                let sw_y = row_rect.center().y;
                let sw_x = row_rect.left() + 18.0;
                ui.painter().circle_filled(
                    egui::pos2(sw_x, sw_y),
                    7.0,
                    preview.surface_container_highest,
                );
                ui.painter().circle_filled(
                    egui::pos2(sw_x + 10.0, sw_y),
                    7.0,
                    preview.primary_container,
                );
                ui.painter()
                    .circle_filled(egui::pos2(sw_x + 20.0, sw_y), 7.5, preview.primary);

                let text_left = sw_x + 36.0;
                let text_rect = egui::Rect::from_min_max(
                    egui::pos2(text_left, row_rect.top() + 7.0),
                    egui::pos2(row_rect.right() - 12.0, row_rect.bottom() - 7.0),
                );
                let title_fg = if selected {
                    theme.on_primary_container
                } else {
                    theme.on_surface
                };
                let desc_fg = if selected {
                    theme.on_primary_container.gamma_multiply(0.86)
                } else {
                    theme.on_surface_variant
                };
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(text_rect)
                        .layout(Layout::top_down(Align::Min)),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(preset.label())
                                    .strong()
                                    .size(13.5)
                                    .color(title_fg),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(preset.description())
                                    .size(11.5)
                                    .color(desc_fg),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    },
                );

                if row_resp.clicked() && !selected {
                    actions.set_theme_preset = Some(preset);
                }
                if idx + 1 < ThemePreset::ALL.len() {
                    ui.add_space(6.0);
                }
            }

            if theme.preset == ThemePreset::LinuxRice {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Hình nền Linux Rice (Pre-baked 1280x720 + Matugen HCT)")
                        .strong()
                        .size(12.5)
                        .color(theme.on_surface),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 156.0).max(90.0);
                    ui.add_sized(
                        vec2(input_w, 30.0),
                        egui::TextEdit::singleline(wallpaper_input_buf)
                            .hint_text("Đường dẫn ảnh PNG / JPG / WebP..."),
                    );

                    let apply_btn = egui::Button::new(
                        RichText::new("Áp dụng")
                            .size(12.0)
                            .color(theme.on_primary_container),
                    )
                    .fill(theme.primary_container)
                    .corner_radius(CornerRadius::same(12));
                    if ui.add(apply_btn).clicked() {
                        let trimmed = wallpaper_input_buf.trim();
                        actions.set_wallpaper_path = Some(if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        });
                    }

                    let reset_btn = egui::Button::new(
                        RichText::new("Mặc định")
                            .size(12.0)
                            .color(theme.on_surface),
                    )
                    .fill(theme.surface_container_high)
                    .corner_radius(CornerRadius::same(12));
                    if ui.add(reset_btn).clicked() {
                        wallpaper_input_buf.clear();
                        actions.set_wallpaper_path = Some(None);
                    }
                });
            }
        });
    });
    ui.add_space(GROUP_GAP_Y);

    // 2. System, Font hierarchy, GPU & RAM telemetry
    arrive::item(ui, settings_since, 4, 14.0, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(1, count), |ui| {
            ui.label(
                RichText::new("Hệ thống & Font")
                    .strong()
                    .size(14.0)
                    .color(theme.on_surface),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Font: Bricolage Grotesque (Display)  |  Be Vietnam Pro (Body)  |  JetBrains Mono",
                )
                .size(12.0)
                .color(theme.on_surface_variant),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("GPU Adapter (D3D11): {gpu_adapter_name}"))
                    .monospace()
                    .size(12.0)
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(format!(
                    "RAM PrivateWS: {:.1} MB  |  WS: {:.1} MB  |  Commit: {:.1} MB",
                    ram.private_working_set_mb, ram.working_set_mb, ram.private_commit_mb
                ))
                .monospace()
                .size(12.0)
                .color(theme.primary),
            );
            ui.label(
                RichText::new(format!(
                    "Engine generation_id: {}  |  active_voices: {}",
                    state.generation_id, state.active_voices
                ))
                .monospace()
                .size(12.0)
                .color(theme.on_surface_variant),
            );
        });
    });
}

fn grouped_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    rounding: CornerRadius,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    Frame::new()
        .fill(theme.panel_fill(theme.surface_container))
        .corner_radius(rounding)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                add_contents(ui);
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m3e_group_corner_radius_matches_single_first_middle_last() {
        assert_eq!(m3e_group_corner_radius(0, 1), CornerRadius::same(20));
        assert_eq!(
            m3e_group_corner_radius(0, 2),
            CornerRadius {
                nw: 20,
                ne: 20,
                sw: 4,
                se: 4,
            }
        );
        assert_eq!(
            m3e_group_corner_radius(1, 2),
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 20,
                se: 20,
            }
        );
        assert_eq!(
            m3e_group_corner_radius(0, 3),
            CornerRadius {
                nw: 20,
                ne: 20,
                sw: 4,
                se: 4,
            }
        );
        assert_eq!(m3e_group_corner_radius(1, 3), CornerRadius::same(4));
        assert_eq!(
            m3e_group_corner_radius(2, 3),
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 20,
                se: 20,
            }
        );
    }
}
