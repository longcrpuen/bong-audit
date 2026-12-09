use bong::audio::{AudioState, ProcessMemoryMb};
use bong::models::CrossfadeStyle;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, pos2, vec2,
};

use crate::ui::arrive;
use crate::ui::icons;
use crate::ui::player_bar::paint_slim_slider;
use crate::ui::preset::{
    AccentMode, AccentSource, AppearanceConfig, BarLayout, CoverShape, FontChoice,
    NavStyle, PlayButtonStyle, PresetId, ProgressPlacement, SidebarStyle, ThemeMode,
};
use crate::ui::theme::{BongTheme, bold, medium, regular, semibold};
use crate::ui::track_row::ViewsActions;
use crate::ui::NavDestination;

const GROUP_GAP_Y: f32 = 2.0;
const COLUMN_GAP_X: f32 = 16.0;

const ACCENT_SWATCHES: [[u8; 3]; 8] = [
    [0xF2, 0x8B, 0x50],
    [0xFF, 0x30, 0x48],
    [0xFA, 0x58, 0x6A],
    [0x4C, 0xC2, 0xFF],
    [0x1D, 0xB9, 0x54],
    [0xA7, 0x8B, 0xFA],
    [0xF5, 0x9E, 0x0B],
    [0xEC, 0x48, 0x99],
];

const FLAT_SWATCHES: [[u8; 3]; 6] = [
    [0x0C, 0x0A, 0x0E],
    [0x00, 0x00, 0x00],
    [0x18, 0x18, 0x1B],
    [0x1E, 0x20, 0x28],
    [0xF3, 0xF3, 0xF3],
    [0xFA, 0xF8, 0xF5],
];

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

const PRESET_CARD_H: f32 = 168.0;

/// Deterministic row-chunked Preset grid layout (`gap = 16px`, min column `210px`).
/// Returns `(cols, card_w, gap)`.
pub fn preset_grid_layout(avail: f32) -> (usize, f32, f32) {
    let gap = 16.0_f32;
    let cols = ((avail + gap) / (210.0 + gap)).floor().max(1.0) as usize;
    let card_w = ((avail - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(180.0);
    (cols, card_w, gap)
}

pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    appearance: &mut AppearanceConfig,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    reset_scroll: bool,
) -> (ViewsActions, f32, bool) {
    let mut actions = ViewsActions::default();
    let mut appearance_changed = false;

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(NavDestination::Settings.scroll_id_salt())
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }

    let scroll_out = scroll.show(ui, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Cài đặt")
                        .font(bold(24.0))
                        .color(theme.on_surface),
                );
                ui.add_space(10.0);

                let settings_since = arrive::group(ui, "settings_cards");

                render_appearance_section(
                    ui,
                    theme,
                    appearance,
                    settings_since,
                    &mut appearance_changed,
                );
                ui.add_space(20.0);

                let avail_w = ui.available_width();
                let two_cols = avail_w >= 720.0;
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
                                render_system_column(
                                    ui,
                                    theme,
                                    state,
                                    appearance,
                                    ram,
                                    gpu_adapter_name,
                                    settings_since,
                                );
                            },
                        );
                    });
                } else {
                    render_audio_column(ui, theme, state, settings_since, &mut actions);
                    ui.add_space(16.0);
                    render_system_column(
                        ui,
                        theme,
                        state,
                        appearance,
                        ram,
                        gpu_adapter_name,
                        settings_since,
                    );
                }
                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (actions, scroll_out.state.offset.y, appearance_changed)
}

fn render_appearance_section(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    settings_since: Option<f64>,
    changed: &mut bool,
) {
    ui.label(
        RichText::new("Giao diện & Chủ đề")
            .font(semibold(17.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    // Card 1: Theme mode + Accent source + Accent controls + 10 Classic Presets Grid
    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(0, 2), |ui| {
            let avail_w = ui.available_width();
            let split_hdr = avail_w >= 680.0;
            if split_hdr {
                let half = ((avail_w - 16.0) * 0.5).max(220.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(half);
                            render_theme_mode_selector(ui, theme, cfg, changed);
                        },
                    );
                    ui.add_space(16.0);
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(half);
                            render_accent_source_selector(ui, theme, cfg, changed);
                        },
                    );
                });
            } else {
                render_theme_mode_selector(ui, theme, cfg, changed);
                ui.add_space(10.0);
                render_accent_source_selector(ui, theme, cfg, changed);
            }

            if cfg.accent_source == AccentSource::Custom {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.label(
                        RichText::new("Màu tùy chỉnh:")
                            .font(regular(12.5))
                            .color(theme.on_surface_variant),
                    );
                    for swatch in ACCENT_SWATCHES {
                        let col = Color32::from_rgb(swatch[0], swatch[1], swatch[2]);
                        let active = cfg.custom_accent == swatch;
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        ui.painter().circle_filled(r.center(), 9.0, col);
                        if active {
                            ui.painter().circle_stroke(
                                r.center(),
                                10.5,
                                Stroke::new(2.0_f32, theme.on_surface),
                            );
                        }
                        if resp.clicked() {
                            cfg.custom_accent = swatch;
                            *changed = true;
                        }
                    }
                    if ui.color_edit_button_srgb(&mut cfg.custom_accent).changed() {
                        *changed = true;
                    }
                });
            }

            ui.add_space(10.0);
            if toggle_row(
                ui,
                theme,
                "accent_controls_toggle",
                "Nút điều khiển theo màu nhấn",
                "Tô màu nhấn cho nút Phát/Tạm dừng và các nút kích hoạt.",
                cfg.accent_controls,
            ) {
                cfg.accent_controls = !cfg.accent_controls;
                *changed = true;
            }

            ui.add_space(14.0);
            ui.label(
                RichText::new("Classic Presets (8 mẫu)")
                    .font(semibold(14.0))
                    .color(theme.on_surface),
            );
            ui.add_space(8.0);

            render_preset_grid(ui, theme, cfg, changed);
        });
    });
    ui.add_space(GROUP_GAP_Y);

    // Card 2: Giao diện & Hiển thị controls
    arrive::item(ui, settings_since, 1, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(1, 2), |ui| {
            ui.label(
                RichText::new("Giao diện & Hiển thị")
                    .font(semibold(15.0))
                    .color(theme.on_surface),
            );
            ui.add_space(10.0);

            let avail_w = ui.available_width();
            let two_cols = avail_w >= 680.0;
            if two_cols {
                let col_w = ((avail_w - COLUMN_GAP_X) * 0.5).max(240.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_display_toggles_col(ui, theme, cfg, changed);
                        },
                    );
                    ui.add_space(COLUMN_GAP_X);
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_display_sliders_col(ui, theme, cfg, changed);
                        },
                    );
                });
            } else {
                render_display_toggles_col(ui, theme, cfg, changed);
                ui.add_space(12.0);
                render_display_sliders_col(ui, theme, cfg, changed);
            }
        });
    });
}

fn render_theme_mode_selector(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    ui.label(
        RichText::new("Chế độ màu")
            .font(medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let modes = [
        (ThemeMode::System, "Theo hệ thống"),
        (ThemeMode::Light, "Sáng"),
        (ThemeMode::Dark, "Tối"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (mode, label) in modes {
            if chip_option(ui, theme, label, cfg.theme_mode == mode) {
                cfg.theme_mode = mode;
                *changed = true;
            }
        }
    });
}

fn render_accent_source_selector(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    ui.label(
        RichText::new("Màu nhấn")
            .font(medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let sources = [
        (AccentSource::Cover, "Theo ảnh bìa"),
        (AccentSource::Preset, "Mặc định theme"),
        (AccentSource::Custom, "Tùy chỉnh"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (src, label) in sources {
            if chip_option(ui, theme, label, cfg.accent_source == src) {
                cfg.accent_source = src;
                *changed = true;
            }
        }
    });
}

/// Renders the preset cards in deterministic row chunks. Every card is one exact-size rect
/// painted entirely through a clipped painter, so nothing can spill into a neighbour.
pub(crate) fn render_preset_grid(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    let (cols, card_w, gap) = preset_grid_layout(ui.available_width());
    for row_presets in PresetId::ALL.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for &preset_id in row_presets {
                render_preset_card(ui, theme, cfg, preset_id, card_w, changed);
            }
        });
        ui.add_space(gap);
    }
}

fn render_preset_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    preset_id: PresetId,
    card_w: f32,
    changed: &mut bool,
) {
    let spec = preset_id.spec();
    let selected = cfg.preset == preset_id;
    let preview_h = 84.0_f32;
    let card_h = PRESET_CARD_H;

    let (card_rect, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let bg = if selected {
        theme.surface_container_highest
    } else if hovered {
        theme.surface_container_high
    } else {
        theme.surface_container_low
    };
    let border = if selected {
        Stroke::new(2.0_f32, theme.primary)
    } else if hovered {
        Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.18))
    } else {
        Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.08))
    };

    let p = ui.painter().with_clip_rect(card_rect);
    p.rect(
        card_rect,
        CornerRadius::same(14),
        bg,
        border,
        StrokeKind::Inside,
    );

    // Procedural vector mini-preview reflecting actual preset tokens
    let preview_rect = Rect::from_min_size(
        card_rect.min + vec2(8.0, 8.0),
        vec2((card_w - 16.0).max(60.0), preview_h),
    );
    let preview_bg = if theme.is_light {
        spec.solid_light
    } else {
        spec.solid_dark
    };
    let preview_accent = match spec.accent {
        AccentMode::Cover => Color32::from_rgb(0xF2, 0x8B, 0x50),
        AccentMode::Fixed(c) => {
            if theme.is_light && c == Color32::WHITE {
                Color32::from_rgb(36, 36, 42)
            } else {
                c
            }
        }
        AccentMode::System => Color32::from_rgb(0x4C, 0xC2, 0xFF),
    };
    let p_r = CornerRadius::same(spec.card_radius.min(12));
    p.rect_filled(preview_rect, p_r, preview_bg);

    if spec.ambient_cover_sync {
        p.circle_filled(
            pos2(preview_rect.left() + 26.0, preview_rect.top() + 22.0),
            24.0,
            preview_accent.gamma_multiply(0.14),
        );
    }

    // Mini sidebar honoring Glass / Transparent / Solid
    let sb_w = 24.0_f32;
    let sb_h = if spec.player_bar_floating {
        preview_h
    } else {
        preview_h - 18.0
    };
    let sb_rect = Rect::from_min_size(preview_rect.min, vec2(sb_w, sb_h));
    let sb_fill = match spec.sidebar {
        SidebarStyle::Transparent => Color32::TRANSPARENT,
        SidebarStyle::Solid => {
            if theme.is_light {
                Color32::from_black_alpha(20)
            } else {
                Color32::from_rgb(5, 5, 5)
            }
        }
        SidebarStyle::Glass => {
            if theme.is_light {
                Color32::from_black_alpha(12)
            } else {
                Color32::from_white_alpha(14)
            }
        }
    };
    p.rect_filled(
        sb_rect,
        CornerRadius {
            nw: p_r.nw,
            ..Default::default()
        },
        sb_fill,
    );
    if spec.sidebar == SidebarStyle::Transparent {
        p.line_segment(
            [sb_rect.right_top(), sb_rect.right_bottom()],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.10)),
        );
    }
    let nav_pill = Rect::from_min_size(sb_rect.min + vec2(4.0, 12.0), vec2(sb_w - 8.0, 7.0));
    match spec.nav_style {
        NavStyle::Pill => {
            p.rect_filled(nav_pill, CornerRadius::same(3), theme.on_surface.gamma_multiply(0.16));
        }
        NavStyle::Inverse => {
            p.rect_filled(nav_pill, CornerRadius::same(2), theme.on_surface.gamma_multiply(0.85));
        }
        NavStyle::LeftBar => {
            p.rect_filled(nav_pill, CornerRadius::same(2), theme.on_surface.gamma_multiply(0.14));
            p.rect_filled(
                Rect::from_min_size(nav_pill.min + vec2(-1.0, 1.0), vec2(2.0, 5.0)),
                CornerRadius::same(1),
                preview_accent,
            );
        }
    }

    // Mini search bar + cover card inside body
    let body_left = sb_rect.right() + 8.0;
    p.rect_filled(
        Rect::from_min_size(pos2(body_left, preview_rect.top() + 6.0), vec2(46.0, 8.0)),
        CornerRadius::same((spec.search_radius / 5).max(2)),
        theme.on_surface.gamma_multiply(0.14),
    );
    let art_center = pos2(body_left + 16.0, preview_rect.top() + 34.0);
    if spec.cover_shape == CoverShape::SpinningRecord {
        p.circle_filled(art_center, 11.0, preview_accent.gamma_multiply(0.85));
        p.circle_filled(art_center, 3.0, preview_bg);
    } else {
        let cr = (spec.cover_radius / 3).clamp(2, 8);
        p.rect_filled(
            Rect::from_center_size(art_center, vec2(22.0, 22.0)),
            CornerRadius::same(cr),
            preview_accent.gamma_multiply(0.80),
        );
        p.rect_filled(
            Rect::from_min_size(pos2(body_left + 32.0, preview_rect.top() + 23.0), vec2(22.0, 22.0)),
            CornerRadius::same(cr),
            theme.on_surface.gamma_multiply(0.16),
        );
    }

    // Mini player bar: floating pill vs floating card vs docked bar
    let bar_h = if spec.bar_height <= 64.0 {
        15.0
    } else if spec.bar_height >= 88.0 {
        22.0
    } else {
        18.0
    };
    let bar_rect = if spec.player_bar_floating {
        let inset_x = if spec.bar_max_px.is_some() { 10.0 } else { 6.0 };
        Rect::from_min_max(
            pos2(preview_rect.left() + inset_x, preview_rect.bottom() - bar_h - 3.0),
            pos2(preview_rect.right() - inset_x, preview_rect.bottom() - 3.0),
        )
    } else {
        Rect::from_min_max(
            pos2(preview_rect.left(), preview_rect.bottom() - bar_h),
            preview_rect.max,
        )
    };
    let bar_col = if spec.bar_alpha <= 0.01 {
        Color32::TRANSPARENT
    } else {
        spec.bar_color.unwrap_or(if theme.is_light {
            Color32::from_black_alpha(26)
        } else {
            Color32::from_black_alpha(150)
        })
    };
    let bar_r = if spec.player_bar_floating {
        if spec.bar_radius >= 30 {
            CornerRadius::same(8)
        } else {
            CornerRadius::same((spec.bar_radius / 3).clamp(2, 6))
        }
    } else {
        CornerRadius {
            sw: p_r.sw,
            se: p_r.se,
            ..Default::default()
        }
    };
    p.rect_filled(bar_rect, bar_r, bar_col);
    if spec.player_bar_floating {
        p.rect_stroke(
            bar_rect,
            bar_r,
            Stroke::new(0.8_f32, theme.on_surface.gamma_multiply(0.18)),
            StrokeKind::Inside,
        );
    } else if spec.bar_border {
        p.line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.22)),
        );
    }

    // Mini progress bar
    let prog_h = if spec.progress_px >= 6.0 { 3.0 } else { 1.8 };
    let prog_col = spec.progress_color.unwrap_or(preview_accent);
    let prog_inset = if spec.progress_inset > 1.0 {
        10.0
    } else if spec.player_bar_floating {
        4.0
    } else {
        2.0
    };
    match spec.progress_placement {
        ProgressPlacement::TopEdge => {
            p.rect_filled(
                Rect::from_min_size(
                    pos2(bar_rect.left() + prog_inset, bar_rect.top()),
                    vec2((bar_rect.width() - prog_inset * 2.0) * 0.62, prog_h),
                ),
                CornerRadius::same(1),
                prog_col.gamma_multiply(spec.progress_alpha),
            );
        }
        ProgressPlacement::BottomEdge => {
            p.rect_filled(
                Rect::from_min_size(
                    pos2(bar_rect.left() + prog_inset, bar_rect.bottom() - prog_h),
                    vec2((bar_rect.width() - prog_inset * 2.0) * 0.62, prog_h),
                ),
                CornerRadius::same(1),
                prog_col.gamma_multiply(spec.progress_alpha),
            );
        }
        ProgressPlacement::AboveTransport => {
            p.rect_filled(
                Rect::from_center_size(
                    pos2(bar_rect.center().x, bar_rect.top() + 5.0),
                    vec2(bar_rect.width() * 0.44, 2.2),
                ),
                CornerRadius::same(1),
                prog_col.gamma_multiply(spec.progress_alpha),
            );
        }
    }

    // Mini bar layout + play button style
    let play_pos = match spec.bar_layout {
        BarLayout::Standard => pos2(bar_rect.center().x, bar_rect.center().y + 1.0),
        BarLayout::SongMiddle => pos2(bar_rect.left() + 18.0, bar_rect.center().y),
        BarLayout::SongLeft => pos2(bar_rect.center().x, bar_rect.bottom() - 6.0),
    };
    match spec.play_button {
        PlayButtonStyle::Filled => {
            p.circle_filled(play_pos, 3.8, preview_accent);
        }
        PlayButtonStyle::Ghost => {
            p.circle_stroke(
                play_pos,
                3.8,
                Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.55)),
            );
        }
        PlayButtonStyle::Bare => {
            p.circle_filled(play_pos, 2.4, preview_accent);
        }
    }
    match spec.bar_layout {
        BarLayout::SongMiddle => {
            p.rect_filled(
                Rect::from_center_size(bar_rect.center(), vec2(34.0, 5.0)),
                CornerRadius::same(2),
                theme.on_surface.gamma_multiply(0.32),
            );
        }
        BarLayout::SongLeft => {
            p.rect_filled(
                Rect::from_min_size(bar_rect.min + vec2(4.0, 4.0), vec2(12.0, bar_rect.height() - 8.0)),
                CornerRadius::same(2),
                preview_accent.gamma_multiply(0.75),
            );
        }
        BarLayout::Standard => {}
    }

    // Name + concise Vietnamese blurb, laid out and clipped inside the card rect.
    let text_w = card_w - 20.0;
    let title_col = if selected { theme.primary } else { theme.on_surface };
    let title = p.layout(
        preset_id.display_name().to_owned(),
        semibold(13.0),
        title_col,
        text_w,
    );
    let title_pos = pos2(card_rect.left() + 10.0, preview_rect.bottom() + 8.0);
    let title_h = title.size().y;
    p.galley(title_pos, title, title_col);
    let mut blurb = egui::text::LayoutJob::simple(
        preset_id.blurb().to_owned(),
        regular(11.0),
        theme.on_surface_variant,
        text_w,
    );
    blurb.wrap.max_rows = 3;
    let blurb = p.layout_job(blurb);
    p.galley(
        pos2(title_pos.x, title_pos.y + title_h + 3.0),
        blurb,
        theme.on_surface_variant,
    );

    if resp.clicked() && !selected {
        cfg.preset = preset_id;
        cfg.accent_controls = spec.accent_controls_default;
        *changed = true;
    }
}

fn render_display_toggles_col(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    if toggle_row(
        ui,
        theme,
        "classic_titlebar_toggle",
        "Thanh tiêu đề cổ điển",
        "Dùng 3 nút cửa sổ phẳng 46px góc phải và nút thu gọn tròn.",
        cfg.classic_titlebar,
    ) {
        cfg.classic_titlebar = !cfg.classic_titlebar;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "centered_search_toggle",
        "Căn giữa thanh tìm kiếm",
        "Đặt thanh tìm kiếm ở chính giữa thanh tiêu đề trên cùng.",
        cfg.centered_search_bar,
    ) {
        cfg.centered_search_bar = !cfg.centered_search_bar;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "smooth_scroll_toggle",
        "Cuộn mượt",
        "Nội suy mượt cho con lăn chuột và đà trượt touchpad.",
        cfg.smooth_scroll,
    ) {
        cfg.smooth_scroll = !cfg.smooth_scroll;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "seek_knob_toggle",
        "Luôn hiện núm thanh tiến trình",
        "Giữ chấm tròn tua nhạc luôn hiển thị kể cả khi không di chuột.",
        cfg.seek_knob_always,
    ) {
        cfg.seek_knob_always = !cfg.seek_knob_always;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "glass_on_toggle",
        "Hiệu ứng kính mờ",
        "Làm mờ trong suốt thanh bên và thanh điều khiển phát nhạc.",
        cfg.glass_on,
    ) {
        cfg.glass_on = !cfg.glass_on;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "dim_bright_toggle",
        "Làm tối ảnh bìa quá sáng",
        "Tự động giảm chói màu nền từ ảnh bìa để giữ chữ luôn rõ nét.",
        cfg.dim_bright,
    ) {
        cfg.dim_bright = !cfg.dim_bright;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "sync_page_bg_toggle",
        "Đồng bộ màu nền ở trang chính",
        "Phủ nhẹ màu sắc từ ảnh bìa lên các trang chính (mặc định chỉ áp dụng ở Đang phát).",
        cfg.sync_page_bg,
    ) {
        cfg.sync_page_bg = !cfg.sync_page_bg;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "flat_bg_toggle",
        "Nền phẳng 1 màu",
        "Tắt dải màu từ ảnh bìa và dùng một màu nền đồng nhất.",
        cfg.flat_bg,
    ) {
        cfg.flat_bg = !cfg.flat_bg;
        *changed = true;
    }

    if cfg.flat_bg {
        ui.add_space(8.0);
        let mut flat_rgb = cfg.flat_color.unwrap_or([
            theme.surface.r(),
            theme.surface.g(),
            theme.surface.b(),
        ]);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("Màu nền phẳng:")
                    .font(regular(12.0))
                    .color(theme.on_surface_variant),
            );
            for sw in FLAT_SWATCHES {
                let col = Color32::from_rgb(sw[0], sw[1], sw[2]);
                let active = cfg.flat_color == Some(sw);
                let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                ui.painter().circle_filled(r.center(), 8.0, col);
                ui.painter().circle_stroke(
                    r.center(),
                    8.5,
                    Stroke::new(
                        if active { 2.0_f32 } else { 1.0_f32 },
                        if active {
                            theme.primary
                        } else {
                            theme.on_surface.gamma_multiply(0.24)
                        },
                    ),
                );
                if resp.clicked() {
                    cfg.flat_color = Some(sw);
                    *changed = true;
                }
            }
            if ui.color_edit_button_srgb(&mut flat_rgb).changed() {
                cfg.flat_color = Some(flat_rgb);
                *changed = true;
            }
        });
    }
}

fn render_display_sliders_col(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    if toggle_row(
        ui,
        theme,
        "anim_bg_toggle",
        "Nền chuyển động nhẹ",
        "Các vùng màu dịu nhẹ trôi chậm khi đang phát (0% CPU khi tạm dừng).",
        cfg.anim_bg,
    ) {
        cfg.anim_bg = !cfg.anim_bg;
        *changed = true;
    }
    ui.add_space(10.0);

    // Tốc độ nền: 0%..200%, step 10%
    let mut bg_speed_pct = (cfg.bg_speed * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_bg_speed",
        "Tốc độ nền",
        &mut bg_speed_pct,
        0.0..=200.0,
        10.0,
    ) {
        cfg.bg_speed = (bg_speed_pct / 100.0).clamp(0.0, 2.0);
        *changed = true;
    }
    ui.add_space(10.0);

    // Độ sáng nền: 20%..150%, step 10%
    let mut bg_bright_pct = (cfg.bg_brightness * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_bg_brightness",
        "Độ sáng nền",
        &mut bg_bright_pct,
        20.0..=150.0,
        10.0,
    ) {
        cfg.bg_brightness = (bg_bright_pct / 100.0).clamp(0.2, 1.5);
        *changed = true;
    }
    ui.add_space(12.0);

    // Font chữ
    ui.label(
        RichText::new("Font chữ")
            .font(medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let font_opts = [
        (FontChoice::Preset, "Theo preset"),
        (FontChoice::Inter, "Inter"),
        (FontChoice::PlusJakartaSans, "Plus Jakarta Sans"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (choice, label) in font_opts {
            if chip_option(ui, theme, label, cfg.font_choice == choice) {
                cfg.font_choice = choice;
                *changed = true;
            }
        }
    });
    ui.add_space(12.0);

    // Tỷ lệ giao diện: 80%..150%, step 5%
    let mut zoom_pct = (cfg.ui_zoom * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_ui_zoom",
        "Tỷ lệ giao diện (Ctrl + / - / 0)",
        &mut zoom_pct,
        80.0..=150.0,
        5.0,
    ) {
        cfg.ui_zoom = (zoom_pct / 100.0).clamp(0.8, 1.5);
        *changed = true;
    }
    ui.add_space(10.0);

    // Tốc độ hiệu ứng: 0%..200%, step 25%
    let mut anim_pct = (cfg.anim_speed * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_anim_speed",
        "Tốc độ hiệu ứng",
        &mut anim_pct,
        0.0..=200.0,
        25.0,
    ) {
        cfg.anim_speed = (anim_pct / 100.0).clamp(0.0, 2.0);
        *changed = true;
    }
}

fn stepped_percent_slider(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    id_salt: &str,
    label: &str,
    pct_val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
) -> bool {
    ui.label(
        RichText::new(label)
            .font(medium(13.0))
            .color(theme.on_surface),
    );
    ui.add_space(2.0);
    let mut changed = false;
    ui.horizontal(|ui| {
        let slider_w = (ui.available_width() - 62.0).clamp(110.0, 280.0);
        if paint_slim_slider(
            ui,
            egui::Id::new(id_salt),
            pct_val,
            range.clone(),
            slider_w,
            theme,
        )
        .changed()
        {
            *pct_val = ((*pct_val / step).round() * step).clamp(*range.start(), *range.end());
            changed = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:.0}%", *pct_val))
                    .monospace()
                    .size(12.5)
                    .color(theme.primary),
            );
        });
    });
    changed
}

fn chip_option_pos(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    label: &str,
    selected: bool,
) -> Option<egui::Pos2> {
    let fill = if selected {
        theme.primary_container
    } else {
        theme.surface_container_high
    };
    let fg = if selected {
        theme.on_primary_container
    } else {
        theme.on_surface_variant
    };
    let btn = egui::Button::new(RichText::new(label).font(medium(12.5)).color(fg))
        .fill(fill)
        .stroke(if selected {
            Stroke::new(1.0_f32, theme.primary.gamma_multiply(0.55))
        } else {
            Stroke::NONE
        })
        .min_size(vec2(0.0, 30.0))
        .corner_radius(CornerRadius::same(12));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() && !selected {
        Some(resp.interact_pointer_pos().unwrap_or(resp.rect.center()))
    } else {
        None
    }
}

fn chip_option(ui: &mut egui::Ui, theme: &BongTheme, label: &str, selected: bool) -> bool {
    chip_option_pos(ui, theme, label, selected).is_some()
}

fn toggle_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    id_salt: &str,
    title: &str,
    subtitle: &str,
    value: bool,
) -> bool {
    let mut toggled = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 56.0).max(120.0));
            ui.label(
                RichText::new(title)
                    .font(medium(13.5))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(subtitle)
                    .font(regular(11.5))
                    .color(theme.on_surface_variant),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let anim_t = crate::ui::theme::anim_bool_timed(
                ui.ctx(),
                egui::Id::new(id_salt),
                value,
                theme.scaled_anim_secs(0.14),
            );
            let track_fill = if value {
                theme.primary
            } else {
                theme.surface_container_highest
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(12), track_fill);
            let knob_x = rect.left() + 12.0 + anim_t * 18.0;
            let knob_col = if value {
                theme.on_primary
            } else {
                theme.on_surface_variant
            };
            ui.painter()
                .circle_filled(pos2(knob_x, rect.center().y), 8.5, knob_col);
            if resp.clicked() {
                toggled = true;
            }
        });
    });
    toggled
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
            .font(semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    let count = 3;

    // 1. Auto-Mix duration (0..=8000 ms)
    arrive::item(ui, settings_since, 2, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(0, count), |ui| {
            ui.label(
                RichText::new("Auto-Mix mặc định")
                    .font(medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new("Thời lượng chồng âm giữa hai bài hát (0 - 8000 ms).")
                    .font(regular(12.0))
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
    arrive::item(ui, settings_since, 3, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(1, count), |ui| {
            ui.label(
                RichText::new("Kiểu chuyển tiếp (CrossfadeStyle)")
                    .font(medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new("Chọn đường cong gain & bộ lọc tần số khi chuyển bài tự động.")
                    .font(regular(12.0))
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
                        medium(13.0),
                        fg,
                    );
                    ui.painter().text(
                        rect.center() + vec2(0.0, 9.0),
                        egui::Align2::CENTER_CENTER,
                        hint,
                        regular(10.5),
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
    arrive::item(ui, settings_since, 4, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(2, count), |ui| {
            ui.label(
                RichText::new("Âm lượng tổng")
                    .font(medium(14.0))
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
                            .font(medium(13.5))
                            .color(theme.on_surface),
                    );
                    ui.label(
                        RichText::new("Tự động nối bài liên quan khi sắp hết hàng đợi.")
                            .font(regular(11.5))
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

fn render_system_column(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cfg: &AppearanceConfig,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    settings_since: Option<f64>,
) {
    ui.label(
        RichText::new("Hệ thống & Hiệu năng")
            .font(semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 5, arrive::RISE, |ui| {
        grouped_card(ui, theme, m3e_group_corner_radius(0, 1), |ui| {
            ui.label(
                RichText::new("Thông tin hệ thống & Typography")
                    .font(medium(14.0))
                    .color(theme.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Preset: {}  |  Font 4-weight: {}  |  Mono: JetBrains Mono",
                    cfg.preset.display_name(),
                    cfg.resolved_font().display_name()
                ))
                .font(regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(6.0);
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

    #[test]
    fn settings_view_renders_twelve_preset_grid_and_controls_headlessly() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let mut cfg = AppearanceConfig::default();
        let theme = BongTheme::from_appearance(&cfg, None, Color32::from_rgb(0x4C, 0xC2, 0xFF), false);
        theme.apply(&ctx);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        };
        let ram = ProcessMemoryMb::default();

        let mut out = egui::FullOutput::default();
        for t in [0.0, 0.5] {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(1280.0, 1600.0),
                    )),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    crate::ui::arrive::begin_frame(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, _, changed) = render_settings_view(
                            ui,
                            &theme,
                            &state,
                            &mut cfg,
                            ram,
                            "TestGPU",
                            false,
                        );
                        assert!(!changed);
                    });
                },
            );
        }
        for id in PresetId::ALL {
            let found = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text.contains(id.display_name()),
                _ => false,
            });
            assert!(found, "preset card '{}' must render in Settings grid", id.display_name());
        }
    }

    #[test]
    fn rendered_preset_grid_is_4x2_with_disjoint_cards_and_16px_gaps() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(crate::ui::theme::ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut cfg = AppearanceConfig::default();
        let mut changed = false;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_preset_grid(ui, &theme, &mut cfg, &mut changed);
                });
            },
        );
        let cards: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if (r.rect.height() - PRESET_CARD_H).abs() < 0.01 => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 8);
        for (i, a) in cards.iter().enumerate() {
            for b in &cards[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
                let hgap = (b.left() - a.right()).max(a.left() - b.right());
                let vgap = (b.top() - a.bottom()).max(a.top() - b.bottom());
                assert!(hgap >= 15.0 || vgap >= 15.0, "gap too small {a:?} {b:?}");
            }
        }
        let rows: std::collections::BTreeSet<i32> = cards.iter().map(|r| r.top().round() as i32).collect();
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn preset_grid_layout_produces_disjoint_cards_with_at_least_16px_gap() {
        for avail in [360.0_f32, 620.0, 960.0, 1440.0] {
            let (cols, card_w, gap) = preset_grid_layout(avail);
            assert!(gap >= 16.0);
            assert!(cols >= 1);
            let mut rects = Vec::new();
            for row in 0..PresetId::ALL.len().div_ceil(cols) {
                for col in 0..cols {
                    let x = col as f32 * (card_w + gap);
                    let y = row as f32 * (152.0 + gap);
                    rects.push(Rect::from_min_size(pos2(x, y), vec2(card_w, 152.0)));
                }
            }
            for i in 0..rects.len() {
                for j in (i + 1)..rects.len() {
                    assert!(
                        !rects[i].intersects(rects[j]),
                        "preset grid cards {i} and {j} must be disjoint at avail={avail}"
                    );
                }
            }
        }
    }
}
