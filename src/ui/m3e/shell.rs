//! Material 3 Expressive (M3E) V8 desktop shell (Wave UI-1e).
//!
//! - Zero vertical sidebar: replaced by a 3-island Floating Top Pill Bar
//! - 100% static playful M3E Collage Backdrop behind all views (0% GPU idle)
//! - Cohesive native M3E layouts across all 5 tabs (`Đang phát`, `Trang chủ`, `Khám phá`,
//!   `Tìm kiếm`, `Thư viện`) + Artist & Playlist detail views, wired with `wheel.rs` + `arrive.rs`
//! - Floating bottom `mini-dock` pill with `Mở Đĩa Morph` CTA on all non-Now-Playing views

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use bong::config::{
    AppLanguage, M3E_CARD_RADIUS_MAX, M3E_CARD_RADIUS_MIN, M3eColorPreset, UiFamily,
};
use bong::models::{
    ArtistSummary, ChartKind, EXPLORE_GENRES, PlaylistSummary, StreamProtocol, Track,
};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Id, LayerId,
    Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, UiBuilder, Vec2,
    epaint::Shadow, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::preset::ThemeMode;
use crate::ui::classic::shelf::{self, SmoothShelf};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts::{
    install_m3e_fonts, m3e_body, m3e_display, m3e_medium, m3e_semibold, medium, regular, bold,
};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::m3e::bento::{BentoRenderInput, BentoState, render_bento_canvas};
use crate::ui::m3e::color::{
    self, DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, M3ePalette, M3eSeedSource,
    generate_palette, palette_for_preset, parse_hex_rgb,
};
use crate::ui::m3e::controls::{
    self, ExpressiveSwitchState, NavPillTabState, SeekbarSpringState, SquircleToggleState,
    TransportGroupState, m3e_codec_chip, m3e_expressive_seekbar, m3e_nav_pill_tab,
    m3e_pill_action_button, m3e_pill_volume_slider, m3e_squircle_icon_button,
    m3e_transport_button_group, m3e_vertical_scroll,
};
use crate::ui::m3e::focus::{
    FOCUS_BOTTOM_BAR_H, FocusViewState, render_focus_view, render_m3e_queue_panel_body,
};
use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D, SpringSpec};
use crate::ui::m3e::settings::{
    M3eSettingsDrawerState, M3eSettingsInput, compute_drawer_bounds, pick_wallpaper_file_native,
    render_m3e_settings_drawer,
};
use crate::ui::m3e::shapes::{
    self, HoverMorphTileState, M3eShapeKind, PLAYING_DISC_MORPH_SHAPES, paint_hover_morph_tile,
};
use crate::ui::m3e::wallpaper::{
    self, DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, WallpaperError, WallpaperState,
};
use crate::ui::state::{
    ArtistSubTab, LibrarySubTab, NavDestination, PlayerBarActions, SearchTab, TrackDownloadStatus,
    ViewsActions, WindowActions, format_duration_ms,
};
use crate::ui::window_frame::{handle_drag_response, handle_edge_resize_hit_targets};

pub const TOP_BAR_H: f32 = 76.0;
pub const MINI_DOCK_H: f32 = 100.0;
pub const QUEUE_DRAWER_WIDTH_PX: f32 = 360.0;
const GLOBAL_SEARCH_DEBOUNCE_SECS: f32 = 0.28;

/// Computes responsive grid column count and exact uniform card width (`2..=6` cols).
pub fn compute_responsive_grid(
    avail_w: f32,
    target_card_w: f32,
    gap: f32,
    min_cols: usize,
    max_cols: usize,
) -> (usize, f32) {
    let min_c = min_cols.max(1);
    let max_c = max_cols.max(min_c);
    let safe_w = avail_w.max(1.0);
    let safe_target = target_card_w.max(40.0);
    let cols = (((safe_w + gap) / (safe_target + gap)).floor() as usize).clamp(min_c, max_c);
    let card_w = ((safe_w - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(1.0);
    (cols, card_w)
}

/// Splits a row `Rect` into non-overlapping `(left_rect, right_rect)` columns with exact `gap`.
pub fn split_two_column_row(row_rect: Rect, gap: f32) -> (Rect, Rect) {
    let col_w = ((row_rect.width() - gap) * 0.5).floor().max(1.0);
    let left_rect = Rect::from_min_size(row_rect.min, vec2(col_w, row_rect.height()));
    let right_x = (left_rect.right() + gap).min(row_rect.right() - 1.0);
    let right_w = (row_rect.right() - right_x).max(1.0).min(col_w);
    let right_rect = Rect::from_min_size(
        pos2(right_x, row_rect.top()),
        vec2(right_w, row_rect.height()),
    );
    (left_rect, right_rect)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum M3eDestination {
    #[default]
    Bento,
    Home,
    Explore,
    Search,
    Library,
}

impl M3eDestination {
    const TOP_TABS: [Self; 4] = [Self::Bento, Self::Home, Self::Explore, Self::Library];

    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Bento => i18n::m3e_text(lang, M3eTextKey::NowPlaying),
            Self::Home => i18n::nav_label(lang, NavDestination::Home),
            Self::Explore => i18n::nav_label(lang, NavDestination::Explore),
            Self::Search => i18n::nav_label(lang, NavDestination::Search),
            Self::Library => i18n::nav_label(lang, NavDestination::Library),
        }
    }

    fn to_nav(self) -> Option<NavDestination> {
        match self {
            Self::Bento => None,
            Self::Home => Some(NavDestination::Home),
            Self::Explore => Some(NavDestination::Explore),
            Self::Search => Some(NavDestination::Search),
            Self::Library => Some(NavDestination::Library),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteCacheKey {
    pub seed: [u8; 3],
    pub preset: Option<M3eColorPreset>,
    pub scheme: M3eColorScheme,
    pub contrast: M3eContrast,
    pub is_dark: bool,
}

#[derive(Debug, Clone)]
pub struct PaletteMemoCache {
    key: Option<PaletteCacheKey>,
    palette: M3ePalette,
    recompute_count: u64,
}

impl Default for PaletteMemoCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PaletteMemoCache {
    pub fn new() -> Self {
        Self {
            key: None,
            palette: palette_for_preset(
                M3eColorPreset::Indigo,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                true,
            ),
            recompute_count: 0,
        }
    }

    pub fn get_or_update(&mut self, key: PaletteCacheKey) -> &M3ePalette {
        if self.key != Some(key) {
            self.palette = match key.preset {
                Some(preset) => palette_for_preset(preset, key.scheme, key.contrast, key.is_dark),
                None => generate_palette(key.seed, key.scheme, key.contrast, key.is_dark),
            };
            self.key = Some(key);
            self.recompute_count = self.recompute_count.saturating_add(1);
        }
        &self.palette
    }

    pub fn current(&self) -> &M3ePalette {
        &self.palette
    }

    pub fn recompute_count(&self) -> u64 {
        self.recompute_count
    }
}

enum WallpaperAsyncEvent {
    Loaded {
        gen: u64,
        path: String,
        result: Result<LoadedWallpaper, WallpaperError>,
    },
    Picked {
        gen: u64,
        path: Option<PathBuf>,
    },
}

pub struct M3eShellState {
    destination: M3eDestination,
    nav_tab_states: [NavPillTabState; 4],
    home_hover_tiles: HashMap<u64, HoverMorphTileState>,
    bento_state: BentoState,
    settings_open: bool,
    settings_drawer_state: M3eSettingsDrawerState,
    palette_cache: PaletteMemoCache,
    last_applied_key: Option<PaletteCacheKey>,
    last_applied_zoom: f32,
    album_seed_cache: Option<(u64, String, [u8; 3])>,
    wallpaper_state: WallpaperState,
    wallpaper_gen: u64,
    picker_gen: u64,
    wallpaper_loading: bool,
    picker_in_flight: bool,
    wallpaper_failed_path: Option<String>,
    wallpaper_error: Option<M3eTextKey>,
    wp_tx: mpsc::Sender<WallpaperAsyncEvent>,
    wp_rx: mpsc::Receiver<WallpaperAsyncEvent>,
    last_needs_repaint: bool,
    mini_transport_group: TransportGroupState,
    mini_art_morph_spring: Spring1D,
    mini_seekbar: SeekbarSpringState,
    mini_queue_btn: SquircleToggleState,
    mini_focus_btn: SquircleToggleState,
    focus_view_open: bool,
    focus_state: FocusViewState,
    queue_drawer_open: bool,
    queue_drawer_spring: Spring1D,
    queue_auto_vibe_switch: ExpressiveSwitchState,
    last_right_island_rect: Rect,
    last_settings_drawer_rect: Option<Rect>,
    last_queue_drawer_rect: Option<Rect>,
    last_mini_dock_rect: Option<Rect>,
    global_search_debounce: Option<(Instant, String)>,
    arrive_armed: bool,
    last_dest: M3eDestination,
    last_detail_open: (bool, bool),
    playing_motion_active: bool,
    last_frame_at: Instant,
}

impl Default for M3eShellState {
    fn default() -> Self {
        let (wp_tx, wp_rx) = mpsc::channel();
        Self {
            destination: M3eDestination::Bento,
            nav_tab_states: [NavPillTabState::default(); 4],
            home_hover_tiles: HashMap::new(),
            bento_state: BentoState::default(),
            settings_open: false,
            settings_drawer_state: M3eSettingsDrawerState::default(),
            palette_cache: PaletteMemoCache::new(),
            last_applied_key: None,
            last_applied_zoom: 1.0,
            album_seed_cache: None,
            wallpaper_state: WallpaperState::default(),
            wallpaper_gen: 0,
            picker_gen: 0,
            wallpaper_loading: false,
            picker_in_flight: false,
            wallpaper_failed_path: None,
            wallpaper_error: None,
            wp_tx,
            wp_rx,
            last_needs_repaint: false,
            mini_transport_group: TransportGroupState::default(),
            mini_art_morph_spring: Spring1D::new(0.0, FAST_SPATIAL),
            mini_seekbar: SeekbarSpringState::default(),
            mini_queue_btn: SquircleToggleState::default(),
            mini_focus_btn: SquircleToggleState::default(),
            focus_view_open: false,
            focus_state: FocusViewState::default(),
            queue_drawer_open: false,
            queue_drawer_spring: Spring1D::new(0.0, FAST_SPATIAL),
            queue_auto_vibe_switch: ExpressiveSwitchState::default(),
            last_right_island_rect: Rect::NOTHING,
            last_settings_drawer_rect: None,
            last_queue_drawer_rect: None,
            last_mini_dock_rect: None,
            global_search_debounce: None,
            arrive_armed: false,
            last_dest: M3eDestination::Bento,
            last_detail_open: (false, false),
            playing_motion_active: false,
            last_frame_at: Instant::now(),
        }
    }
}

impl M3eShellState {
    #[inline]
    pub fn is_settings_open(&self) -> bool {
        self.settings_open
    }

    #[inline]
    pub fn close_settings(&mut self) {
        self.settings_open = false;
    }

    #[inline]
    pub fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            self.queue_drawer_open = false;
        }
    }

    #[inline]
    pub fn is_queue_open(&self) -> bool {
        self.queue_drawer_open
    }

    #[inline]
    pub fn close_queue(&mut self) {
        self.queue_drawer_open = false;
    }

    #[inline]
    pub fn toggle_queue_drawer(&mut self) {
        self.queue_drawer_open = !self.queue_drawer_open;
        if self.queue_drawer_open {
            self.settings_open = false;
        }
    }

    #[inline]
    pub fn is_focus_open(&self) -> bool {
        self.focus_view_open
    }

    #[inline]
    pub fn close_focus(&mut self) {
        self.focus_view_open = false;
    }

    #[inline]
    pub fn toggle_focus(&mut self) {
        self.focus_view_open = !self.focus_view_open;
    }

    #[cfg(test)]
    pub fn last_right_island_rect(&self) -> Rect {
        self.last_right_island_rect
    }

    #[cfg(test)]
    pub fn last_settings_drawer_rect(&self) -> Option<Rect> {
        self.last_settings_drawer_rect
    }

    #[cfg(test)]
    pub fn last_queue_drawer_rect(&self) -> Option<Rect> {
        self.last_queue_drawer_rect
    }

    #[cfg(test)]
    pub fn last_mini_dock_rect(&self) -> Option<Rect> {
        self.last_mini_dock_rect
    }

    #[cfg(test)]
    pub fn destination(&self) -> M3eDestination {
        self.destination
    }

    pub fn release_wallpaper_buffers(&mut self) {
        self.wallpaper_state.release_buffers();
        self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
        self.wallpaper_loading = false;
    }

    pub fn on_gpu_device_reset(&mut self) {
        self.release_wallpaper_buffers();
        self.last_applied_key = None;
    }

    pub fn needs_repaint(&self) -> bool {
        self.last_needs_repaint
    }

    pub fn playing_motion_active(&self) -> bool {
        self.playing_motion_active
    }

    fn sync_arrive_transition(&mut self, ctx: &egui::Context, detail_open: (bool, bool)) {
        let dest_changed = self.destination != self.last_dest;
        let detail_changed = detail_open != self.last_detail_open;
        if dest_changed || detail_changed {
            let ui_time = ctx.input(|i| i.time);
            crate::ui::arrive::page(ctx, ui_time);
            self.arrive_armed = true;
            self.last_dest = self.destination;
            self.last_detail_open = detail_open;
        }
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        let s = self.palette_cache.current().bg_base;
        [
            f32::from(s.r()) / 255.0,
            f32::from(s.g()) / 255.0,
            f32::from(s.b()) / 255.0,
            1.0,
        ]
    }

    pub fn render_frame(
        &mut self,
        ctx: &egui::Context,
        classic: &mut ClassicShell,
        mut input: ClassicFrameInput<'_>,
    ) -> ClassicFrameOutput {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame_at = now;

        crate::ui::arrive::begin_frame_with_speed(ctx, classic.appearance.anim_speed);
        crate::ui::classic::shelf::begin_frame(ctx);
        crate::ui::row_drag::begin_frame(ctx);
        crate::ui::classic::widgets::set_frame_download_status(
            ctx,
            std::sync::Arc::clone(&input.downloads.status_map),
        );

        let mut config_changed = false;

        // 1) Drain off-UI-thread wallpaper load & native picker events.
        while let Ok(ev) = self.wp_rx.try_recv() {
            match ev {
                WallpaperAsyncEvent::Loaded { gen, path, result } => {
                    if gen != self.wallpaper_gen {
                        continue;
                    }
                    self.wallpaper_loading = false;
                    match result {
                        Ok(wp) => {
                            let seed = wp.dominant_seed;
                            self.wallpaper_state.set_loaded(path, wp);
                            self.wallpaper_failed_path = None;
                            self.wallpaper_error = None;
                            if classic.appearance.m3e.cached_wallpaper_seed != Some(seed) {
                                classic.appearance.m3e.cached_wallpaper_seed = Some(seed);
                                config_changed = true;
                            }
                        }
                        Err(err) => {
                            self.wallpaper_failed_path = Some(path);
                            self.wallpaper_error = Some(map_wallpaper_error(&err));
                        }
                    }
                }
                WallpaperAsyncEvent::Picked { gen, path } => {
                    self.picker_in_flight = false;
                    if gen != self.picker_gen {
                        continue;
                    }
                    if let Some(pb) = path {
                        let path_str = pb.to_string_lossy().into_owned();
                        classic.appearance.m3e.wallpaper_path = Some(path_str.clone());
                        classic.appearance.m3e.wallpaper_enabled = true;
                        classic.appearance.m3e.cached_wallpaper_seed = None;
                        self.wallpaper_failed_path = None;
                        self.wallpaper_error = None;
                        self.wallpaper_state.clear();
                        config_changed = true;
                        if input.window_visible && !input.window_minimized {
                            self.spawn_wallpaper_load(ctx, path_str);
                        }
                    }
                }
            }
        }

        // Release wallpaper buffers when disabled or minimized/hidden.
        let desired_wp_path = classic.appearance.m3e.wallpaper_path.as_deref();
        if !classic.appearance.m3e.wallpaper_enabled
            || input.window_minimized
            || !input.window_visible
        {
            if self.wallpaper_state.has_buffers() || self.wallpaper_loading {
                self.release_wallpaper_buffers();
            }
        } else {
            if let Some(loaded_path) = self.wallpaper_state.source_path() {
                if desired_wp_path != Some(loaded_path) {
                    self.release_wallpaper_buffers();
                    self.wallpaper_failed_path = None;
                }
            }
            if let Some(path) = desired_wp_path {
                if !self.wallpaper_state.has_buffers()
                    && !self.wallpaper_loading
                    && !self.picker_in_flight
                    && self.wallpaper_failed_path.as_deref() != Some(path)
                {
                    self.spawn_wallpaper_load(ctx, path.to_string());
                }
            }
        }

        // 2) Resolve active track artwork, memoized seed & M3E Expressive palette.
        let is_dark = match classic.appearance.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !classic.sys_light,
        };

        let display_track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref());
        let cover_url = display_track
            .and_then(|t| t.artwork_url.as_deref())
            .map(str::trim)
            .filter(|u| !u.is_empty());
        if let Some(u) = cover_url {
            let _ = input.artwork.get_or_request(ctx, u);
        }

        let (seed, active_preset) =
            self.resolve_seed_and_preset(classic, display_track, cover_url, input.artwork);
        let effective_scheme = if active_preset == Some(M3eColorPreset::Monochrome) {
            M3eColorScheme::Monochrome
        } else {
            classic.appearance.m3e.color_scheme
        };
        let cache_key = PaletteCacheKey {
            seed,
            preset: active_preset,
            scheme: effective_scheme,
            contrast: classic.appearance.m3e.contrast,
            is_dark,
        };
        let palette = *self.palette_cache.get_or_update(cache_key);

        install_m3e_fonts(ctx, false, classic.appearance.m3e.font_pairing);
        let target_zoom = classic.appearance.ui_zoom.clamp(0.8, 1.5);
        if (target_zoom - self.last_applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(target_zoom);
            self.last_applied_zoom = target_zoom;
        }
        if self.last_applied_key != Some(cache_key) {
            apply_m3e_style(ctx, &palette, is_dark);
            self.last_applied_key = Some(cache_key);
        }

        // 3) 100% Static Zero-Overlap Backdrop on LayerId::background() (zero animation, zero blur).
        let screen_rect = ctx.screen_rect();
        let bg_painter = ctx.layer_painter(LayerId::background());
        let paint_static_backdrop = |p: &egui::Painter| {
            shapes::paint_m3e_backdrop(
                p,
                screen_rect,
                &palette,
                classic.appearance.m3e.backdrop_preset,
                classic.appearance.m3e.backdrop_dash_mode,
                classic.appearance.m3e.backdrop_seed,
            );
        };
        if classic.appearance.m3e.wallpaper_enabled && input.window_visible && !input.window_minimized
        {
            if let Some(tex) = self.wallpaper_state.ensure_texture(ctx) {
                bg_painter.rect_filled(screen_rect, CornerRadius::ZERO, palette.bg_base);
                let uv = aspect_fill_uv(screen_rect.size(), tex.size_vec2());
                bg_painter.image(tex.id(), screen_rect, uv, Color32::WHITE);
                bg_painter.rect_filled(
                    screen_rect,
                    CornerRadius::ZERO,
                    unorm_black(classic.appearance.m3e.wallpaper_scrim),
                );
            } else {
                paint_static_backdrop(&bg_painter);
            }
        } else {
            paint_static_backdrop(&bg_painter);
        }

        let mut out = ClassicFrameOutput::default();
        let lang = classic.appearance.language;

        if !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.settings_open {
                self.settings_open = false;
            } else if self.queue_drawer_open {
                self.queue_drawer_open = false;
            } else if self.focus_view_open {
                self.focus_view_open = false;
            } else if input.window_fullscreen {
                out.win_actions.toggle_fullscreen = true;
            }
        }

        let in_focus = self.focus_view_open || input.window_fullscreen;
        if in_focus {
            self.last_mini_dock_rect = None;
            let focus_out = render_focus_view(
                ctx,
                &palette,
                lang,
                classic,
                dt,
                self.settings_open,
                self.queue_drawer_open,
                &mut self.focus_state,
                &mut input,
                &mut out,
            );
            if focus_out.close_requested {
                self.focus_view_open = false;
                if input.window_fullscreen {
                    out.win_actions.toggle_fullscreen = true;
                }
            }
            if focus_out.toggle_settings {
                self.toggle_settings();
            }
            if focus_out.toggle_queue_drawer {
                self.toggle_queue_drawer();
            }
            if std::mem::take(&mut out.player_actions.toggle_queue_drawer) {
                self.toggle_queue_drawer();
            }
            if std::mem::take(&mut out.player_actions.toggle_now_playing) {
                self.focus_view_open = false;
                if input.window_fullscreen {
                    out.win_actions.toggle_fullscreen = true;
                }
            }

            let wp_err_str = self.wallpaper_error.map(|k| i18n::m3e_text(lang, k));
            let settings_out = render_m3e_settings_drawer(
                ctx,
                self.settings_open,
                &mut classic.appearance,
                &mut self.settings_drawer_state,
                M3eSettingsInput {
                    palette: &palette,
                    seed,
                    lang,
                    is_dark,
                    edit_mode: self.bento_state.edit_mode,
                    wallpaper_loading: self.wallpaper_loading,
                    wallpaper_error: wp_err_str,
                    top_inset: TOP_BAR_H,
                    bottom_inset: FOCUS_BOTTOM_BAR_H,
                },
            );
            self.last_settings_drawer_rect = settings_out.drawer_rect;
            config_changed |= settings_out.config_changed;
            if settings_out.close_requested {
                self.settings_open = false;
            }
            if settings_out.toggle_edit_mode {
                self.bento_state.edit_mode = !self.bento_state.edit_mode;
                self.focus_view_open = false;
                self.destination = M3eDestination::Bento;
                if input.window_fullscreen {
                    out.win_actions.toggle_fullscreen = true;
                }
            }
            if settings_out.pick_wallpaper {
                self.spawn_wallpaper_picker(ctx, lang);
            }
            if settings_out.clear_wallpaper {
                self.picker_gen = self.picker_gen.wrapping_add(1);
                self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
                self.wallpaper_loading = false;
                self.wallpaper_failed_path = None;
                self.wallpaper_error = None;
                self.wallpaper_state.clear();
                classic.appearance.m3e.wallpaper_enabled = false;
                classic.appearance.m3e.wallpaper_path = None;
                classic.appearance.m3e.cached_wallpaper_seed = None;
                config_changed = true;
            }

            let queue_repaint = self.render_global_queue_drawer(
                ctx,
                &palette,
                lang,
                classic,
                dt,
                TOP_BAR_H,
                FOCUS_BOTTOM_BAR_H,
                &mut input,
                &mut out.view_actions,
            );

            let switched_to_classic =
                settings_out.switch_to_classic || classic.appearance.ui_family == UiFamily::Classic;
            if settings_out.switch_to_classic {
                classic.appearance.ui_family = UiFamily::Classic;
            }
            if switched_to_classic {
                self.release_wallpaper_buffers();
                self.settings_open = false;
                self.queue_drawer_open = false;
                self.focus_view_open = false;
                classic.sync_appearance(ctx, None, input.theme_preset, true);
            } else if config_changed || out.view_actions.save_dsp_config {
                classic.save_config();
            }

            handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);
            self.playing_motion_active =
                input.state.is_playing && input.window_visible && !input.window_minimized;
            classic.arrive_active = crate::ui::arrive::is_active(ctx);
            classic.shelf_scroll_active = crate::ui::classic::shelf::is_active(ctx);
            classic.row_drag_active = crate::ui::row_drag::is_dragging(input.row_drag);
            self.last_needs_repaint = focus_out.needs_repaint
                || settings_out.needs_repaint
                || queue_repaint
                || input.state.is_buffering;
            if self.last_needs_repaint {
                ctx.request_repaint();
            }
            return out;
        }

        let show_bento = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();
        let initial_loading = !show_bento && is_m3e_page_initial_loading(self.destination, &input);
        let bg_loading = !show_bento
            && !initial_loading
            && is_m3e_background_loading(self.destination, &input);

        // 4) Floating Top Pill Island Bar (zero vertical sidebar).
        let mut top_nav_repaint = false;
        egui::TopBottomPanel::top("m3e_floating_top_bar")
            .exact_height(TOP_BAR_H)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin {
                        left: 22,
                        right: 22,
                        top: 16,
                        bottom: 4,
                    }),
            )
            .show(ctx, |ui| {
                top_nav_repaint = self.render_floating_top_bar(
                    ui,
                    &palette,
                    lang,
                    classic,
                    &input,
                    bg_loading,
                    &mut out,
                );
            });

        // Flush debounced global search query.
        if let Some((armed_at, ref q)) = self.global_search_debounce {
            let elapsed = now.saturating_duration_since(armed_at).as_secs_f32();
            if elapsed >= GLOBAL_SEARCH_DEBOUNCE_SECS {
                let query = q.clone();
                self.global_search_debounce = None;
                if out.submit_search_query.is_none() && !query.trim().is_empty() {
                    out.submit_search_query = Some(query);
                }
            } else {
                let wait = std::time::Duration::from_secs_f32(
                    (GLOBAL_SEARCH_DEBOUNCE_SECS - elapsed).max(0.016),
                );
                out.debounce_repaint = Some(match out.debounce_repaint {
                    Some(prev) => prev.min(wait),
                    None => wait,
                });
            }
        }

        // 5) Floating Bottom `mini-dock` Pill on all non-Now-Playing views.
        let mut mini_dock_repaint = false;
        let show_bento_post_nav = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none()
            && !out.view_actions.close_playlist_page
            && !out.view_actions.close_artist_page;
        if !show_bento_post_nav {
            let dock_resp = egui::TopBottomPanel::bottom("m3e_mini_dock")
                .exact_height(MINI_DOCK_H)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin {
                            left: 22,
                            right: 22,
                            top: 4,
                            bottom: 10,
                        }),
                )
                .show(ctx, |ui| {
                    mini_dock_repaint = self.render_mini_dock(
                        ui,
                        &palette,
                        lang,
                        classic,
                        dt,
                        &mut input,
                        &mut out.player_actions,
                        &mut out.view_actions,
                    );
                });
            self.last_mini_dock_rect = Some(dock_resp.response.rect);
        } else {
            self.last_mini_dock_rect = None;
        }

        let detail_open = (input.playlist_page.is_some(), input.artist_page.is_some());
        self.sync_arrive_transition(ctx, detail_open);

        let show_bento_now = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();

        // 6) Main Content Area: V8 Now Playing Bento OR Native M3E 5-Tab / Detail Pages.
        let mut bento_needs_repaint = false;
        let mut bento_playing_motion = false;
        let mut page_hover_repaint = false;
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                if show_bento_now {
                    let bento_out = render_bento_canvas(
                        ui,
                        &mut classic.appearance.m3e,
                        &mut self.bento_state,
                        BentoRenderInput {
                            audio: input.state,
                            dsp: &classic.appearance.audio_dsp,
                            liked_ids: input.liked_ids,
                            liked_tracks: input.liked_tracks,
                            history: input.history,
                            home_feed: input.home_feed,
                            downloads: input.downloads,
                            artwork: input.artwork,
                            seek_wheel: input.seek_wheel,
                            volume_wheel: input.volume_wheel,
                            wheel_target_ms: classic.seek_latch.wheel_target_ms,
                            queue_drawer_open: self.queue_drawer_open,
                            palette: &palette,
                            lang,
                            is_dark,
                            arrive_active: self.arrive_armed,
                        },
                    );
                    bento_needs_repaint = bento_out.needs_repaint;
                    bento_playing_motion = bento_out.playing_motion_active;
                    config_changed |= bento_out.config_changed;
                    let prev_player = std::mem::take(&mut out.player_actions);
                    out.player_actions =
                        merge_player_actions(prev_player, bento_out.player_actions);
                    let prev_views = std::mem::take(&mut out.view_actions);
                    out.view_actions = merge_views_actions(prev_views, bento_out.view_actions);
                } else {
                    let cur_view_key = classic.current_view_key(
                        input.explore_state,
                        input.search_state,
                        input.artist_page,
                        input.playlist_page,
                    );
                    if cur_view_key != classic.last_view_key {
                        classic.last_view_key = cur_view_key;
                        classic.pending_scroll_reset = true;
                        classic.tab_changed_this_frame = true;
                    }
                    let reset_scroll = std::mem::take(&mut classic.pending_scroll_reset);
                    let card_r = card_corner_radius(&classic.appearance.m3e);

                    Frame::new()
                        .outer_margin(Margin::symmetric(22, 8))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .show(ui, |ui| {
                            if initial_loading {
                                render_m3e_loading_skeleton(ui, &palette, card_r);
                            } else {
                                let (page_actions, submit_q, hover_rep) = self.render_native_tab_view(
                                    ui,
                                    &palette,
                                    lang,
                                    classic,
                                    &mut input,
                                    card_r,
                                    dt,
                                    reset_scroll,
                                );
                                page_hover_repaint = hover_rep;
                                if submit_q.is_some() {
                                    out.submit_search_query = submit_q;
                                }
                                let prev_views = std::mem::take(&mut out.view_actions);
                                out.view_actions = merge_views_actions(prev_views, page_actions);
                            }
                        });
                }
            });

        if out.view_actions.go_search {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }
        if out.submit_search_query.is_some() {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }

        if std::mem::take(&mut out.player_actions.toggle_queue_drawer) {
            self.toggle_queue_drawer();
        }
        if std::mem::take(&mut out.player_actions.toggle_now_playing) {
            self.toggle_focus();
        }

        // 7) Right Slide-In `M3E Studio` Inspector & Global `Queue Drawer` (mutually exclusive).
        let drawer_bottom_inset = if !show_bento_post_nav {
            MINI_DOCK_H
        } else {
            0.0
        };
        let wp_err_str = self.wallpaper_error.map(|k| i18n::m3e_text(lang, k));
        let settings_out = render_m3e_settings_drawer(
            ctx,
            self.settings_open,
            &mut classic.appearance,
            &mut self.settings_drawer_state,
            M3eSettingsInput {
                palette: &palette,
                seed,
                lang,
                is_dark,
                edit_mode: self.bento_state.edit_mode,
                wallpaper_loading: self.wallpaper_loading,
                wallpaper_error: wp_err_str,
                top_inset: TOP_BAR_H,
                bottom_inset: drawer_bottom_inset,
            },
        );
        self.last_settings_drawer_rect = settings_out.drawer_rect;

        let queue_drawer_repaint = self.render_global_queue_drawer(
            ctx,
            &palette,
            lang,
            classic,
            dt,
            TOP_BAR_H,
            drawer_bottom_inset,
            &mut input,
            &mut out.view_actions,
        );

        config_changed |= settings_out.config_changed;
        if settings_out.close_requested {
            self.settings_open = false;
        }
        if settings_out.toggle_edit_mode {
            self.bento_state.edit_mode = !self.bento_state.edit_mode;
            self.destination = M3eDestination::Bento;
            if input.playlist_page.is_some() {
                out.view_actions.close_playlist_page = true;
            }
            if input.artist_page.is_some() {
                out.view_actions.close_artist_page = true;
            }
        }
        if settings_out.pick_wallpaper {
            self.spawn_wallpaper_picker(ctx, lang);
        }
        if settings_out.clear_wallpaper {
            self.picker_gen = self.picker_gen.wrapping_add(1);
            self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
            self.wallpaper_loading = false;
            self.wallpaper_failed_path = None;
            self.wallpaper_error = None;
            self.wallpaper_state.clear();
            classic.appearance.m3e.wallpaper_enabled = false;
            classic.appearance.m3e.wallpaper_path = None;
            classic.appearance.m3e.cached_wallpaper_seed = None;
            config_changed = true;
        }

        let switched_to_classic =
            settings_out.switch_to_classic || classic.appearance.ui_family == UiFamily::Classic;
        if settings_out.switch_to_classic {
            classic.appearance.ui_family = UiFamily::Classic;
        }
        if switched_to_classic {
            self.release_wallpaper_buffers();
            self.settings_open = false;
            self.queue_drawer_open = false;
            self.focus_view_open = false;
            classic.sync_appearance(ctx, None, input.theme_preset, true);
        } else if config_changed || out.view_actions.save_dsp_config {
            classic.save_config();
        }

        // 8) Edge Resize Hit Targets + Zero-Idle Repaint Gating + ~30 FPS Playing Cadence.
        self.sync_arrive_transition(ctx, detail_open);
        handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);

        self.playing_motion_active = (if show_bento_now {
            bento_playing_motion || input.state.is_playing
        } else {
            input.state.is_playing
        }) && input.window_visible
            && !input.window_minimized;

        classic.arrive_active = crate::ui::arrive::is_active(ctx);
        classic.shelf_scroll_active = crate::ui::classic::shelf::is_active(ctx);
        classic.row_drag_active = crate::ui::row_drag::is_dragging(input.row_drag);

        self.last_needs_repaint = top_nav_repaint
            || bento_needs_repaint
            || mini_dock_repaint
            || page_hover_repaint
            || settings_out.needs_repaint
            || queue_drawer_repaint
            || input.state.is_buffering
            || classic.arrive_active;
        if self.last_needs_repaint {
            ctx.request_repaint();
        } else if initial_loading || bg_loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        out
    }

    fn resolve_seed_and_preset(
        &mut self,
        classic: &ClassicShell,
        display_track: Option<&Track>,
        cover_url: Option<&str>,
        artwork: &ArtworkCache,
    ) -> ([u8; 3], Option<M3eColorPreset>) {
        match classic.appearance.m3e.seed_source {
            M3eSeedSource::AlbumArt => {
                let Some(track) = display_track else {
                    let p = classic.appearance.m3e.color_preset;
                    return (p.seed_rgb(), Some(p));
                };
                let Some(url) = cover_url else {
                    let p = classic.appearance.m3e.color_preset;
                    return (p.seed_rgb(), Some(p));
                };
                if let Some((cached_id, ref cached_url, cached_seed)) = self.album_seed_cache {
                    if cached_id == track.id && cached_url == url {
                        return (cached_seed, None);
                    }
                }
                if let Some(small) = artwork.small_image(url) {
                    let w = small.size[0] as u32;
                    let h = small.size[1] as u32;
                    if w > 0 && h > 0 && !small.pixels.is_empty() {
                        let mut rgba = Vec::with_capacity(small.pixels.len() * 4);
                        for px in &small.pixels {
                            rgba.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]);
                        }
                        let seed = color::extract_dominant_seed(&rgba, w, h);
                        self.album_seed_cache = Some((track.id, url.to_string(), seed));
                        return (seed, None);
                    }
                }
                if let Some(col) = artwork.accent_color(url) {
                    return ([col.r(), col.g(), col.b()], None);
                }
                let p = classic.appearance.m3e.color_preset;
                (p.seed_rgb(), Some(p))
            }
            M3eSeedSource::Preset => {
                let p = classic.appearance.m3e.color_preset;
                (p.seed_rgb(), Some(p))
            }
            M3eSeedSource::Wallpaper => (
                self.wallpaper_state
                    .dominant_seed()
                    .or(classic.appearance.m3e.cached_wallpaper_seed)
                    .unwrap_or(DEFAULT_M3E_SEED),
                None,
            ),
            M3eSeedSource::Custom => (
                parse_hex_rgb(&classic.appearance.m3e.custom_seed_hex).unwrap_or(DEFAULT_M3E_SEED),
                None,
            ),
        }
    }

    #[cfg(test)]
    fn resolve_seed(
        &mut self,
        classic: &ClassicShell,
        display_track: Option<&Track>,
        cover_url: Option<&str>,
        artwork: &ArtworkCache,
    ) -> [u8; 3] {
        self.resolve_seed_and_preset(classic, display_track, cover_url, artwork)
            .0
    }

    fn spawn_wallpaper_load(&mut self, ctx: &egui::Context, path: String) {
        self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
        let gen = self.wallpaper_gen;
        self.wallpaper_loading = true;
        self.wallpaper_error = None;
        let tx = self.wp_tx.clone();
        let repaint_ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("m3e-wallpaper-load".into())
            .spawn(move || {
                let result = wallpaper::load_wallpaper(Path::new(&path), DEFAULT_MAX_WALLPAPER_DIM);
                let _ = tx.send(WallpaperAsyncEvent::Loaded { gen, path, result });
                repaint_ctx.request_repaint();
            })
            .is_err()
        {
            self.wallpaper_loading = false;
            self.wallpaper_error = Some(M3eTextKey::WallpaperErrLoadFailed);
        }
    }

    fn spawn_wallpaper_picker(&mut self, ctx: &egui::Context, lang: AppLanguage) {
        if self.picker_in_flight {
            return;
        }
        self.picker_gen = self.picker_gen.wrapping_add(1);
        let gen = self.picker_gen;
        self.picker_in_flight = true;
        let tx = self.wp_tx.clone();
        let repaint_ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("m3e-wallpaper-picker".into())
            .spawn(move || {
                let path = pick_wallpaper_file_native(lang);
                let _ = tx.send(WallpaperAsyncEvent::Picked { gen, path });
                repaint_ctx.request_repaint();
            })
            .is_err()
        {
            self.picker_in_flight = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_global_queue_drawer(
        &mut self,
        ctx: &egui::Context,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &ClassicShell,
        dt: f32,
        top_inset: f32,
        bottom_inset: f32,
        input: &mut ClassicFrameInput<'_>,
        actions: &mut ViewsActions,
    ) -> bool {
        self.queue_drawer_spring
            .set_spec(SpringSpec::from_preset(classic.appearance.m3e.motion_preset));
        self.queue_drawer_spring
            .set_target(if self.queue_drawer_open { 1.0 } else { 0.0 });
        let mut needs_repaint = self.queue_drawer_spring.step(dt);

        let slide_t = self.queue_drawer_spring.value.clamp(0.0, 1.0);
        if !self.queue_drawer_open && slide_t <= 0.01 && self.queue_drawer_spring.is_settled() {
            self.last_queue_drawer_rect = None;
            return needs_repaint;
        }

        let screen = ctx.screen_rect();
        if screen.width() <= 0.0 || screen.height() <= 0.0 {
            self.last_queue_drawer_rect = None;
            return needs_repaint;
        }

        let (scrim_rect, sheet_rect) = compute_drawer_bounds(
            screen,
            top_inset,
            bottom_inset,
            QUEUE_DRAWER_WIDTH_PX,
            slide_t,
        );
        if scrim_rect.height() <= 0.0 {
            self.last_queue_drawer_rect = None;
            return needs_repaint;
        }

        egui::Area::new(Id::new("bong_m3e_queue_scrim"))
            .order(egui::Order::Foreground)
            .movable(false)
            .constrain(false)
            .fade_in(false)
            .fixed_pos(scrim_rect.min)
            .default_size(scrim_rect.size())
            .show(ctx, |ui| {
                ui.set_clip_rect(scrim_rect);
                ui.painter().rect_filled(
                    scrim_rect,
                    CornerRadius::ZERO,
                    unorm_black(0.32 * slide_t),
                );
                let left_rect = Rect::from_min_max(
                    scrim_rect.min,
                    pos2(sheet_rect.left().max(scrim_rect.left()), scrim_rect.bottom()),
                );
                if self.queue_drawer_open
                    && left_rect.width() > 0.0
                    && left_rect.height() > 0.0
                    && ui.allocate_rect(left_rect, Sense::click()).clicked()
                {
                    self.queue_drawer_open = false;
                }
            });

        let sheet_resp = egui::Area::new(Id::new("bong_m3e_queue_sheet"))
            .order(egui::Order::Foreground)
            .movable(false)
            .constrain(false)
            .fade_in(false)
            .fixed_pos(sheet_rect.min)
            .default_size(sheet_rect.size())
            .show(ctx, |ui| {
                ui.set_clip_rect(sheet_rect.intersect(scrim_rect));
                Frame::new()
                    .fill(palette.surface_container_low)
                    .corner_radius(CornerRadius {
                        nw: 26,
                        sw: 26,
                        ne: 0,
                        se: 0,
                    })
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_size(sheet_rect.size());
                        ui.set_max_size(sheet_rect.size());

                        Frame::new()
                            .inner_margin(Margin {
                                left: 18,
                                right: 14,
                                top: 16,
                                bottom: 10,
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} ({})",
                                            i18n::m3e_text(lang, M3eTextKey::QueueDrawer),
                                            input.state.queue.len()
                                        ))
                                        .font(font_semibold(ui.ctx(), 18.0))
                                        .color(palette.on_surface),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (close_r, close_resp) = ui.allocate_exact_size(
                                            vec2(32.0, 32.0),
                                            Sense::click(),
                                        );
                                        let close_resp =
                                            close_resp.on_hover_cursor(CursorIcon::PointingHand);
                                        ui.painter().circle_filled(
                                            close_r.center(),
                                            16.0,
                                            if close_resp.hovered() {
                                                palette.surface_container_highest
                                            } else {
                                                palette.surface_container_high
                                            },
                                        );
                                        vector::paint_icon(
                                            ui.painter(),
                                            IconKey::Close,
                                            close_r.center(),
                                            14.0,
                                            palette.on_surface,
                                        );
                                        if close_resp.clicked() {
                                            self.queue_drawer_open = false;
                                        }

                                        if !input.state.queue.is_empty() {
                                            let (clr_r, clr_resp) = ui.allocate_exact_size(
                                                vec2(32.0, 32.0),
                                                Sense::click(),
                                            );
                                            let clr_resp = clr_resp
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .on_hover_text(i18n::m3e_text(
                                                    lang,
                                                    M3eTextKey::ClearQueue,
                                                ));
                                            if clr_resp.hovered() {
                                                ui.painter().circle_filled(
                                                    clr_r.center(),
                                                    16.0,
                                                    palette.surface_container_high,
                                                );
                                            }
                                            vector::paint_icon(
                                                ui.painter(),
                                                IconKey::Trash,
                                                clr_r.center(),
                                                15.0,
                                                palette.on_surface_variant,
                                            );
                                            if clr_resp.clicked() {
                                                actions.clear_queue = true;
                                            }
                                        }
                                    });
                                });
                            });

                        Frame::new()
                            .inner_margin(Margin {
                                left: 14,
                                right: 14,
                                top: 2,
                                bottom: 14,
                            })
                            .show(ui, |ui| {
                                ui.set_width((sheet_rect.width() - 28.0).max(200.0));
                                needs_repaint |= render_m3e_queue_panel_body(
                                    ui,
                                    Id::new("m3e_global_queue_list"),
                                    "m3e_global_queue_scroll",
                                    palette,
                                    lang,
                                    classic.appearance.m3e.motion_preset,
                                    classic,
                                    input,
                                    &mut self.queue_auto_vibe_switch,
                                    actions,
                                );
                            });
                    });
            });

        self.last_queue_drawer_rect = Some(sheet_rect);
        ctx.move_to_top(sheet_resp.response.layer_id);
        needs_repaint
    }

    #[allow(clippy::too_many_arguments)]
    fn render_floating_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        bg_loading: bool,
        out: &mut ClassicFrameOutput,
    ) -> bool {
        let mut needs_repaint = false;
        let bar_rect = ui.max_rect();
        let island_fill = unorm_tint(palette.surface_container_low, 0.88);
        let pill_r = CornerRadius::same(24);
        let motion = classic.appearance.m3e.motion_preset;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            // 1) Left Brand Island: circular 32 px `primary` badge (`B`) + bold Display `Bông`
            let brand_resp = Frame::new()
                .fill(island_fill)
                .corner_radius(pill_r)
                .inner_margin(Margin {
                    left: 8,
                    right: 14,
                    top: 6,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (badge_rect, _) =
                            ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        ui.painter()
                            .circle_filled(badge_rect.center(), 16.0, palette.primary);
                        ui.painter().text(
                            badge_rect.center(),
                            Align2::CENTER_CENTER,
                            "B",
                            font_display(ui.ctx(), 16.0),
                            palette.on_primary,
                        );
                        ui.label(
                            RichText::new("Bông")
                                .font(font_display(ui.ctx(), 17.0))
                                .color(palette.on_surface),
                        );
                    });
                });
            let left_end = brand_resp.response.rect.right();

            // 2) Center Nav Island + Persistent Global Search Pill
            let tab_labels: [&str; 4] =
                std::array::from_fn(|i| M3eDestination::TOP_TABS[i].label(lang));
            let mut tabs_w = 24.0;
            for lbl in tab_labels {
                let g = ui
                    .painter()
                    .layout_no_wrap(lbl.to_string(), font_medium(ui.ctx(), 13.0), palette.on_surface);
                tabs_w += (g.size().x + 28.0).max(62.0) + 4.0;
            }
            let search_pill_w = if bar_rect.width() >= 1120.0 {
                190.0
            } else if bar_rect.width() >= 920.0 {
                148.0
            } else {
                116.0
            };
            let center_est_w = tabs_w + search_pill_w + 16.0;

            let edit_g = ui.painter().layout_no_wrap(
                i18n::m3e_text(lang, M3eTextKey::EditAndPin).to_string(),
                font_medium(ui.ctx(), 12.5),
                palette.on_surface,
            );
            let studio_g = ui.painter().layout_no_wrap(
                i18n::m3e_text(lang, M3eTextKey::M3eSettings).to_string(),
                font_medium(ui.ctx(), 12.5),
                palette.on_surface,
            );
            let edit_btn_w = edit_g.size().x + 26.0;
            let studio_btn_w = studio_g.size().x + 26.0;
            let loader_w = if bg_loading { 30.0 } else { 0.0 };
            // [loader?] [Edit & Pin] [M3E Studio] | [Fullscreen] [Minimize] [Maximize] [Close]
            let right_island_w = 20.0
                + loader_w
                + edit_btn_w
                + 6.0
                + studio_btn_w
                + 14.0
                + (28.0 * 4.0)
                + (6.0 * 3.0);

            let free_before_center = ((bar_rect.center().x - center_est_w * 0.5) - left_end - 8.0)
                .min(
                    (bar_rect.right() - left_end - center_est_w - right_island_w - 20.0)
                        .max(6.0),
                )
                .max(6.0);

            let (_, drag_left_resp) = ui.allocate_exact_size(
                vec2(free_before_center, 44.0),
                Sense::click_and_drag(),
            );
            handle_drag_response(&drag_left_resp, &mut out.win_actions);

            // Center Nav + Global Search Pill Island.
            Frame::new()
                .fill(island_fill)
                .corner_radius(pill_r)
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let no_detail = input.playlist_page.is_none() && input.artist_page.is_none();
                        for (idx, &dest) in M3eDestination::TOP_TABS.iter().enumerate() {
                            let active = self.destination == dest && no_detail;
                            let (tab_resp, tab_rep) = m3e_nav_pill_tab(
                                ui,
                                dest.label(lang),
                                active,
                                palette,
                                motion,
                                &mut self.nav_tab_states[idx],
                            );
                            needs_repaint |= tab_rep;
                            if tab_resp.clicked() {
                                self.navigate_to(dest, classic, input, out);
                                ui.ctx().request_repaint();
                            }
                        }

                        ui.add_space(4.0);

                        // Persistent Global Search Pill (`Tìm nhanh...` / `Search...`).
                        let search_bg = if self.destination == M3eDestination::Search {
                            palette.secondary_container
                        } else {
                            palette.surface_container_high
                        };
                        Frame::new()
                            .fill(search_bg)
                            .corner_radius(CornerRadius::same(17))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_height(26.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (ic_r, _) =
                                        ui.allocate_exact_size(vec2(14.0, 22.0), Sense::hover());
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::Search,
                                        ic_r.center(),
                                        13.0,
                                        palette.on_surface_variant,
                                    );
                                    let clear_reserve = if classic.search_bar.query_input.is_empty()
                                    {
                                        0.0
                                    } else {
                                        20.0
                                    };
                                    let edit_w = (search_pill_w - 34.0 - clear_reserve).max(60.0);
                                    let resp = ui.add(
                                        TextEdit::singleline(&mut classic.search_bar.query_input)
                                            .id(Id::new("m3e_global_search_pill"))
                                            .hint_text(i18n::m3e_text(
                                                lang,
                                                M3eTextKey::GlobalSearchHint,
                                            ))
                                            .font(font_body(ui.ctx(), 12.5))
                                            .frame(false)
                                            .desired_width(edit_w),
                                    );
                                    if classic.search_bar.focus_requested {
                                        resp.request_focus();
                                        classic.search_bar.focus_requested = false;
                                    }
                                    if resp.changed() {
                                        let trimmed =
                                            classic.search_bar.query_input.trim().to_string();
                                        if !trimmed.is_empty() {
                                            if self.destination != M3eDestination::Search
                                                || input.playlist_page.is_some()
                                                || input.artist_page.is_some()
                                            {
                                                self.navigate_to(
                                                    M3eDestination::Search,
                                                    classic,
                                                    input,
                                                    out,
                                                );
                                            }
                                            self.global_search_debounce =
                                                Some((Instant::now(), trimmed));
                                        } else {
                                            self.global_search_debounce = None;
                                        }
                                    }
                                    let enter_pressed = (resp.lost_focus() || resp.has_focus())
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if enter_pressed {
                                        let trimmed =
                                            classic.search_bar.query_input.trim().to_string();
                                        if !trimmed.is_empty() {
                                            self.global_search_debounce = None;
                                            self.navigate_to(
                                                M3eDestination::Search,
                                                classic,
                                                input,
                                                out,
                                            );
                                            out.submit_search_query = Some(trimmed);
                                        }
                                    }
                                    if !classic.search_bar.query_input.is_empty() {
                                        let (clr_r, clr_resp) = ui.allocate_exact_size(
                                            vec2(16.0, 22.0),
                                            Sense::click(),
                                        );
                                        let clr_resp =
                                            clr_resp.on_hover_cursor(CursorIcon::PointingHand);
                                        vector::paint_icon(
                                            ui.painter(),
                                            IconKey::Close,
                                            clr_r.center(),
                                            10.0,
                                            palette.on_surface_variant,
                                        );
                                        if clr_resp.clicked() {
                                            classic.search_bar.query_input.clear();
                                            self.global_search_debounce = None;
                                        }
                                    }
                                });
                            });
                    });
                });

            // 3) Right Action Island flush-right + draggable spacer before it.
            // Outer `right_to_left` aligns ONLY the constrained island Frame to the right edge;
            // inner `left_to_right` renders `[Edit & Pin] [M3E Studio] | [Fullscreen] [Minimize] [Maximize] [Close]`
            // tightly hugging its content width with zero trailing stretch when maximized.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                ui.allocate_ui_with_layout(
                    vec2(right_island_w, 42.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(right_island_w);
                        ui.set_max_width(right_island_w);

                        let island_resp = Frame::new()
                            .fill(island_fill)
                            .corner_radius(pill_r)
                            .inner_margin(Margin {
                                left: 10,
                                right: 10,
                                top: 5,
                                bottom: 5,
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;

                                    if bg_loading {
                                        let (lr, _) = ui.allocate_exact_size(
                                            vec2(24.0, 24.0),
                                            Sense::hover(),
                                        );
                                        controls::m3e_buffer_loader(
                                            ui.painter(),
                                            lr.center(),
                                            24.0,
                                            true,
                                            ui.input(|i| i.time),
                                            palette,
                                        );
                                    }

                                    if m3e_pill_action_button(
                                        ui,
                                        i18n::m3e_text(lang, M3eTextKey::EditAndPin),
                                        self.bento_state.edit_mode,
                                        palette.tertiary,
                                        palette.on_tertiary,
                                        palette.surface_container_high,
                                        palette.on_surface,
                                        32.0,
                                    )
                                    .clicked()
                                    {
                                        self.bento_state.edit_mode = !self.bento_state.edit_mode;
                                        if self.bento_state.edit_mode {
                                            self.navigate_to(
                                                M3eDestination::Bento,
                                                classic,
                                                input,
                                                out,
                                            );
                                        }
                                        ui.ctx().request_repaint();
                                    }

                                    if m3e_pill_action_button(
                                        ui,
                                        i18n::m3e_text(lang, M3eTextKey::M3eSettings),
                                        self.settings_open,
                                        palette.primary_container,
                                        palette.on_primary_container,
                                        palette.surface_container_high,
                                        palette.on_surface,
                                        32.0,
                                    )
                                    .clicked()
                                    {
                                        self.toggle_settings();
                                        ui.ctx().request_repaint();
                                    }

                                    // Hairline vertical divider before Windows chrome controls.
                                    let (div_r, _) =
                                        ui.allocate_exact_size(vec2(2.0, 20.0), Sense::hover());
                                    ui.painter().line_segment(
                                        [
                                            pos2(div_r.center().x, div_r.top() + 2.0),
                                            pos2(div_r.center().x, div_r.bottom() - 2.0),
                                        ],
                                        Stroke::new(1.0_f32, unorm_tint(palette.outline, 0.45)),
                                    );

                                    render_window_ctrl_button(
                                        ui,
                                        palette,
                                        WindowCtrlKind::Fullscreen,
                                        input.window_maximized,
                                        input.window_fullscreen,
                                        &mut out.win_actions,
                                    );
                                    render_window_ctrl_button(
                                        ui,
                                        palette,
                                        WindowCtrlKind::Minimize,
                                        input.window_maximized,
                                        input.window_fullscreen,
                                        &mut out.win_actions,
                                    );
                                    render_window_ctrl_button(
                                        ui,
                                        palette,
                                        WindowCtrlKind::Maximize,
                                        input.window_maximized,
                                        input.window_fullscreen,
                                        &mut out.win_actions,
                                    );
                                    render_window_ctrl_button(
                                        ui,
                                        palette,
                                        WindowCtrlKind::Close,
                                        input.window_maximized,
                                        input.window_fullscreen,
                                        &mut out.win_actions,
                                    );
                                });
                            });
                        self.last_right_island_rect = island_resp.response.rect;
                    },
                );

                let avail = ui.available_rect_before_wrap();
                if avail.width() > 6.0 {
                    let (_, drag_right_resp) = ui.allocate_exact_size(
                        vec2(avail.width(), 44.0),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_right_resp, &mut out.win_actions);
                }
            });
        });

        needs_repaint
    }

    fn navigate_to(
        &mut self,
        dest: M3eDestination,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        out: &mut ClassicFrameOutput,
    ) {
        self.destination = dest;
        if let Some(nav) = dest.to_nav() {
            classic.nav = nav;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
            if dest == M3eDestination::Search {
                classic.search_bar.focus_requested = true;
            }
            out.nav_switched = Some(nav);
        } else {
            if input.playlist_page.is_some() {
                out.view_actions.close_playlist_page = true;
            }
            if input.artist_page.is_some() {
                out.view_actions.close_artist_page = true;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_mini_dock(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &ClassicShell,
        dt: f32,
        input: &mut ClassicFrameInput<'_>,
        player_actions: &mut PlayerBarActions,
        view_actions: &mut ViewsActions,
    ) -> bool {
        let mut needs_repaint = false;
        let track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref())
            .cloned();

        self.mini_art_morph_spring
            .set_spec(SpringSpec::from_preset(classic.appearance.m3e.motion_preset));
        self.mini_art_morph_spring
            .set_target(if input.state.is_playing { 1.0 } else { 0.0 });
        needs_repaint |= self.mini_art_morph_spring.step(dt);

        let motion = classic.appearance.m3e.motion_preset;
        let morph_lbl = i18n::m3e_text(lang, M3eTextKey::OpenMorphDisc);
        let morph_g = ui.painter().layout_no_wrap(
            morph_lbl.to_string(),
            font_medium(ui.ctx(), 12.5),
            palette.on_primary,
        );
        let morph_btn_w = morph_g.size().x + 26.0;

        Frame::new()
            .fill(unorm_tint(palette.surface_container_high, 0.94))
            .corner_radius(CornerRadius::same(26))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(16, 8))
            .show(ui, |ui| {
                let total_w = ui.available_width().max(320.0);
                let show_vol = total_w >= 920.0;
                let left_w = (total_w * 0.24).clamp(150.0, 250.0);
                let right_w = morph_btn_w + 80.0 + if show_vol { 132.0 } else { 0.0 };
                let dock_h = 66.0;
                let (row_rect, _) = ui.allocate_exact_size(vec2(total_w, dock_h), Sense::hover());

                let left_rect = Rect::from_min_size(row_rect.min, vec2(left_w, dock_h));
                let right_rect = Rect::from_min_size(
                    pos2(
                        (row_rect.right() - right_w).max(left_rect.right() + 8.0),
                        row_rect.top(),
                    ),
                    vec2(right_w, dock_h),
                );
                let center_left = (left_rect.right() + 12.0).min(right_rect.left());
                let center_right = (right_rect.left() - 12.0).max(center_left);
                let center_rect = Rect::from_min_max(
                    pos2(center_left, row_rect.top()),
                    pos2(center_right, row_rect.bottom()),
                );

                // Left zone: morphing thumb + title & artist.
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_mini_dock_left")
                        .max_rect(left_rect),
                    |ui| {
                        ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let thumb_rect =
                                ui.allocate_exact_size(vec2(46.0, 46.0), Sense::click());
                            let tex_id = track
                                .as_ref()
                                .and_then(|t| t.artwork_url.as_deref())
                                .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                            let target_shape = PLAYING_DISC_MORPH_SHAPES[0];
                            let morphed = shapes::morph_shapes(
                                M3eShapeKind::Squircle.polygon(),
                                target_shape.polygon(),
                                self.mini_art_morph_spring.value,
                            );
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                thumb_rect.0,
                                &morphed,
                                tex_id,
                                palette.secondary_container,
                                Color32::WHITE,
                            );
                            if tex_id.is_none() {
                                vector::paint_icon(
                                    ui.painter(),
                                    IconKey::MusicNote,
                                    thumb_rect.0.center(),
                                    18.0,
                                    palette.on_secondary_container,
                                );
                            }
                            if input.state.is_buffering {
                                controls::m3e_buffer_loader(
                                    ui.painter(),
                                    thumb_rect.0.center(),
                                    24.0,
                                    true,
                                    ui.input(|i| i.time),
                                    palette,
                                );
                            }
                            if thumb_rect.1.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                self.destination = M3eDestination::Bento;
                                if input.playlist_page.is_some() {
                                    view_actions.close_playlist_page = true;
                                }
                                if input.artist_page.is_some() {
                                    view_actions.close_artist_page = true;
                                }
                                ui.ctx().request_repaint();
                            }

                            let text_w = (left_w - 58.0).max(50.0);
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 46.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(text_w);
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    let title_text = track
                                        .as_ref()
                                        .map(|t| t.title.as_str())
                                        .unwrap_or_else(|| {
                                            i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying)
                                        });
                                    let artist_text =
                                        track.as_ref().map(|t| t.artist.as_str()).unwrap_or("");
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title_text)
                                                .font(font_semibold(ui.ctx(), 13.0))
                                                .color(palette.on_surface),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    if !artist_text.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(artist_text)
                                                    .font(font_body(ui.ctx(), 11.5))
                                                    .color(palette.on_surface_variant),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                },
                            );
                        });
                    },
                );

                // Center zone: transport buttons above expressive seekbar + timestamps.
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_mini_dock_center")
                        .max_rect(center_rect),
                    |ui| {
                        ui.set_clip_rect(center_rect.intersect(ui.clip_rect()));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let ctrl_w = 156.0_f32.min(center_rect.width());
                            let side_pad = ((center_rect.width() - ctrl_w) * 0.5).max(0.0);
                            ui.horizontal(|ui| {
                                if side_pad > 0.0 {
                                    ui.add_space(side_pad);
                                }
                                let transport_out = m3e_transport_button_group(
                                    ui,
                                    input.state.is_playing,
                                    34.0,
                                    palette,
                                    motion,
                                    &mut self.mini_transport_group,
                                );
                                needs_repaint |= transport_out.needs_repaint;
                                if transport_out.prev {
                                    player_actions.prev = true;
                                }
                                if transport_out.toggle_pause {
                                    player_actions.toggle_pause = true;
                                }
                                if transport_out.next {
                                    player_actions.next = true;
                                }
                            });

                            let dur_ms = input
                                .state
                                .duration_ms
                                .max(track.as_ref().map_or(0, |t| t.duration_ms));
                            let pos_ms = classic
                                .seek_latch
                                .wheel_target_ms
                                .unwrap_or(input.state.position_ms)
                                .min(dur_ms.max(input.state.position_ms));
                            let progress = if dur_ms > 0 {
                                (pos_ms as f64 / dur_ms as f64) as f32
                            } else {
                                0.0
                            };
                            let dur_secs = (dur_ms as f64 / 1000.0) as f32;
                            let shown_ms = self
                                .mini_seekbar
                                .drag_progress
                                .map(|p| {
                                    (f64::from(p.clamp(0.0, 1.0)) * dur_ms as f64)
                                        .round()
                                        .max(0.0) as u64
                                })
                                .unwrap_or(pos_ms);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(
                                    RichText::new(format_duration_ms(shown_ms))
                                        .font(FontId::monospace(11.0))
                                        .color(palette.on_surface_variant),
                                );
                                let slider_w = (ui.available_width() - 48.0).max(56.0);
                                ui.allocate_ui_with_layout(
                                    vec2(slider_w, 30.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_width(slider_w);
                                        let s_out = m3e_expressive_seekbar(
                                            ui,
                                            progress,
                                            dur_secs,
                                            input.state.is_playing,
                                            palette,
                                            motion,
                                            &mut self.mini_seekbar,
                                        );
                                        needs_repaint |= s_out.needs_repaint;
                                        input.seek_wheel.hover(&s_out.response);
                                        if let Some(p) = s_out.seek_to {
                                            let target_ms = (f64::from(p.clamp(0.0, 1.0))
                                                * dur_ms as f64)
                                                .round()
                                                .max(0.0)
                                                as u64;
                                            if s_out.response.dragged() {
                                                player_actions.seek_preview_ms = Some(target_ms);
                                            } else {
                                                player_actions.seek_commit_ms = Some(target_ms);
                                            }
                                        }
                                    },
                                );
                                ui.label(
                                    RichText::new(format_duration_ms(dur_ms))
                                        .font(FontId::monospace(11.0))
                                        .color(palette.on_surface_variant),
                                );
                            });
                        });
                    },
                );

                // Right zone: Volume (with VolumeWheel) + Queue Drawer + Focus View + Mở Đĩa Morph.
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_mini_dock_right")
                        .max_rect(right_rect),
                    |ui| {
                        ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            if m3e_pill_action_button(
                                ui,
                                morph_lbl,
                                true,
                                palette.primary,
                                palette.on_primary,
                                palette.primary,
                                palette.on_primary,
                                34.0,
                            )
                            .clicked()
                            {
                                self.destination = M3eDestination::Bento;
                                if input.playlist_page.is_some() {
                                    view_actions.close_playlist_page = true;
                                }
                                if input.artist_page.is_some() {
                                    view_actions.close_artist_page = true;
                                }
                                ui.ctx().request_repaint();
                            }

                            let (focus_r, focus_rep) = m3e_squircle_icon_button(
                                ui,
                                self.focus_view_open,
                                vec2(34.0, 34.0),
                                palette,
                                motion,
                                &mut self.mini_focus_btn,
                                |painter, r, fg| {
                                    vector::paint_icon(
                                        painter,
                                        IconKey::ChevronUp,
                                        r.center(),
                                        15.0,
                                        fg,
                                    );
                                },
                            );
                            needs_repaint |= focus_rep;
                            if focus_r
                                .on_hover_text(i18n::m3e_text(lang, M3eTextKey::FocusView))
                                .clicked()
                            {
                                player_actions.toggle_now_playing = true;
                            }

                            let (q_r, q_rep) = m3e_squircle_icon_button(
                                ui,
                                self.queue_drawer_open,
                                vec2(34.0, 34.0),
                                palette,
                                motion,
                                &mut self.mini_queue_btn,
                                |painter, r, fg| {
                                    vector::paint_icon(
                                        painter,
                                        IconKey::UpNext,
                                        r.center(),
                                        15.0,
                                        fg,
                                    );
                                },
                            );
                            needs_repaint |= q_rep;
                            if q_r
                                .on_hover_text(i18n::m3e_text(lang, M3eTextKey::QueueDrawer))
                                .clicked()
                            {
                                player_actions.toggle_queue_drawer = true;
                            }

                            if show_vol {
                                if let Some(next_vol) = m3e_pill_volume_slider(
                                    ui,
                                    input.state.volume,
                                    palette,
                                    60.0,
                                    Some(input.volume_wheel),
                                ) {
                                    player_actions.set_volume = Some(next_vol);
                                }
                            }
                        });
                    },
                );
            });

        needs_repaint
    }

    #[allow(clippy::too_many_arguments)]
    fn render_native_tab_view(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &mut ClassicShell,
        input: &mut ClassicFrameInput<'_>,
        card_r: CornerRadius,
        dt: f32,
        reset_scroll: bool,
    ) -> (ViewsActions, Option<String>, bool) {
        let mut actions = ViewsActions::default();
        let mut submit_query = None;
        let mut hover_repaint = false;
        let motion = classic.appearance.m3e.motion_preset;

        if let Some(playlist_page) = input.playlist_page {
            render_playlist_detail_view(
                ui,
                palette,
                lang,
                card_r,
                playlist_page,
                input,
                reset_scroll,
                &mut actions,
            );
            return (actions, submit_query, hover_repaint);
        }

        if let Some(artist_page) = input.artist_page {
            render_artist_detail_view(
                ui,
                palette,
                lang,
                card_r,
                artist_page,
                input,
                reset_scroll,
                &mut actions,
            );
            return (actions, submit_query, hover_repaint);
        }

        match self.destination {
            M3eDestination::Bento | M3eDestination::Home => {
                hover_repaint |= render_home_tab(
                    ui,
                    palette,
                    lang,
                    card_r,
                    motion,
                    dt,
                    classic,
                    reset_scroll,
                    &mut self.home_hover_tiles,
                    input,
                    &mut actions,
                );
            }
            M3eDestination::Explore => {
                render_explore_tab(ui, palette, lang, card_r, reset_scroll, input, &mut actions);
            }
            M3eDestination::Search => {
                submit_query = render_search_tab(
                    ui,
                    palette,
                    lang,
                    card_r,
                    classic,
                    reset_scroll,
                    input,
                    &mut actions,
                );
            }
            M3eDestination::Library => {
                render_library_tab(
                    ui,
                    palette,
                    lang,
                    card_r,
                    classic,
                    reset_scroll,
                    input,
                    &mut actions,
                );
            }
        }

        (actions, submit_query, hover_repaint)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_home_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    classic: &ClassicShell,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
) -> bool {
    let mut hover_repaint = false;
    let since = crate::ui::arrive::group(ui, "m3e_home_group");
    m3e_vertical_scroll(ui, "m3e_home_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 16.0;

        // Hero Banner (`primary_container`) with `tertiary` `Phát trộn ngay` CTA.
        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(palette.primary_container)
                .corner_radius(card_r)
                .inner_margin(Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(i18n::nav_label(lang, NavDestination::Home))
                                    .font(font_display(ui.ctx(), 24.0))
                                    .color(palette.on_primary_container),
                            );
                            ui.label(
                                RichText::new(i18n::tr(
                                    lang,
                                    "Tuyển chọn nhanh & danh sách phát dành riêng cho bạn",
                                    "Curated mixes and quick picks tailored for you",
                                ))
                                .font(font_body(ui.ctx(), 13.5))
                                .color(unorm_tint(palette.on_primary_container, 0.85)),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let shuffle_pool: Vec<Track> = if !input.home_feed.quick_picks.is_empty()
                            {
                                input.home_feed.quick_picks.clone()
                            } else if !input.liked_tracks.is_empty() {
                                input.liked_tracks.to_vec()
                            } else {
                                input.history.iter().map(|h| h.to_track()).collect()
                            };
                            if m3e_pill_action_button(
                                ui,
                                i18n::m3e_text(lang, M3eTextKey::PlayShuffleNow),
                                true,
                                palette.tertiary,
                                palette.on_tertiary,
                                palette.tertiary,
                                palette.on_tertiary,
                                40.0,
                            )
                            .clicked()
                                && !shuffle_pool.is_empty()
                            {
                                let idx = (ui.input(|i| i.time * 1000.0) as usize)
                                    % shuffle_pool.len();
                                actions.set_queue_and_play = Some((shuffle_pool, idx));
                            }
                        });
                    });
                });
        });

        // Quick Picks single-row horizontal carousel (`SmoothShelfState`).
        if !input.home_feed.quick_picks.is_empty() {
            crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let shelf_id = "m3e_home_quick_picks";
                        render_m3e_shelf_header(
                            ui,
                            palette,
                            &classic.theme,
                            i18n::tr(lang, "Gợi ý nhanh", "Quick Picks"),
                            shelf_id,
                        );
                        ui.add_space(10.0);
                        hover_repaint |= render_m3e_track_shelf(
                            ui,
                            shelf_id,
                            &classic.theme,
                            &input.home_feed.quick_picks,
                            palette,
                            motion,
                            dt,
                            reset_scroll,
                            hover_tiles,
                            input.artwork,
                            actions,
                        );
                    });
            });
        }

        // Mixed Selections single-row horizontal carousels (`SmoothShelfState`).
        for (s_idx, shelf) in input.home_feed.mixed_selections.iter().enumerate() {
            if shelf.playlists.is_empty() {
                continue;
            }
            crate::ui::arrive::item(ui, since, s_idx + 2, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let title = i18n::localize_soundcloud_shelf_title(&shelf.title, lang);
                        let shelf_id = format!("m3e_home_mix_{s_idx}");
                        render_m3e_shelf_header(
                            ui,
                            palette,
                            &classic.theme,
                            &title,
                            &shelf_id,
                        );
                        ui.add_space(10.0);
                        hover_repaint |= render_m3e_playlist_shelf(
                            ui,
                            &shelf_id,
                            &classic.theme,
                            &shelf.playlists,
                            palette,
                            motion,
                            dt,
                            reset_scroll,
                            hover_tiles,
                            input.artwork,
                            actions,
                        );
                    });
            });
        }

        if input.home_feed.quick_picks.is_empty() && input.home_feed.mixed_selections.is_empty() {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.88))
                .corner_radius(card_r)
                .inner_margin(Margin::same(24))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                            .font(font_body(ui.ctx(), 14.0))
                            .color(palette.on_surface_variant),
                    );
                });
        }
        ui.add_space(12.0);
    });
    hover_repaint
}

fn render_m3e_shelf_header(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    theme: &crate::ui::classic::theme::BongTheme,
    title: &str,
    shelf_id: &str,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(font_semibold(ui.ctx(), 17.0))
                .color(palette.on_surface),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            shelf::render_shelf_steppers(ui, theme, shelf_id);
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_shelf_card(
    ui: &mut egui::Ui,
    salt_tag: &str,
    item_id: u64,
    idx: usize,
    tile_key: u64,
    artwork_url: Option<&str>,
    fallback_icon: IconKey,
    title: &str,
    subtitle: &str,
    card_w: f32,
    row_h: f32,
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
) -> (bool, bool) {
    let mut needs_repaint = false;
    let mut clicked = false;
    let (cell_rect, _) = ui.allocate_exact_size(vec2(card_w, row_h), Sense::hover());
    if !ui.is_rect_visible(cell_rect) {
        return (false, false);
    }
    ui.scope_builder(
        UiBuilder::new()
            .id_salt((salt_tag, item_id, idx))
            .max_rect(cell_rect),
        |ui| {
            ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
            let resp = ui
                .interact(
                    cell_rect,
                    ui.id().with((salt_tag, "click", item_id, idx)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            let st = hover_tiles.entry(tile_key).or_default();
            needs_repaint |= st.step(resp.hovered(), motion, dt);

            let art_dim = (card_w - 8.0).max(40.0);
            let art_rect = Rect::from_min_size(
                pos2(cell_rect.left() + 4.0, cell_rect.top() + 4.0),
                Vec2::splat(art_dim),
            );
            let tex_id = artwork_url.and_then(|u| artwork.get_or_request(ui.ctx(), u));
            paint_hover_morph_tile(
                ui.painter(),
                art_rect,
                M3eShapeKind::Squircle,
                M3eShapeKind::Circle,
                st.hover_spring.value,
                tex_id,
                palette.secondary_container,
                palette,
            );
            if tex_id.is_none() && st.hover_spring.value < 0.2 {
                vector::paint_icon(
                    ui.painter(),
                    fallback_icon,
                    art_rect.center(),
                    22.0,
                    palette.on_secondary_container,
                );
            }
            if resp.clicked() {
                clicked = true;
            }

            let text_rect = Rect::from_min_max(
                pos2(cell_rect.left() + 2.0, art_rect.bottom() + 6.0),
                pos2(cell_rect.right() - 2.0, cell_rect.bottom()),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt((salt_tag, "cap", item_id, idx))
                    .max_rect(text_rect),
                |ui| {
                    ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(font_semibold(ui.ctx(), 12.5))
                                .color(palette.on_surface),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .font(font_body(ui.ctx(), 11.5))
                                .color(palette.on_surface_variant),
                        )
                        .truncate(),
                    );
                },
            );
        },
    );
    (needs_repaint, clicked)
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_track_shelf(
    ui: &mut egui::Ui,
    shelf_id: &str,
    theme: &crate::ui::classic::theme::BongTheme,
    tracks: &[Track],
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let mut needs_repaint = false;
    let card_w = 164.0;
    let gap = 14.0;
    let row_h = card_w + 48.0;

    SmoothShelf::new(shelf_id, theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, track) in tracks.iter().take(24).enumerate() {
                    let (rep, clicked) = render_m3e_shelf_card(
                        ui,
                        "m3e_home_track",
                        track.id,
                        idx,
                        track.id ^ 0xA5A5,
                        track.artwork_url.as_deref(),
                        IconKey::MusicNote,
                        &track.title,
                        &track.artist,
                        card_w,
                        row_h,
                        palette,
                        motion,
                        dt,
                        hover_tiles,
                        artwork,
                    );
                    needs_repaint |= rep;
                    if clicked {
                        actions.set_queue_and_play = Some((tracks.to_vec(), idx));
                    }
                }
            });
        });
    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_playlist_shelf(
    ui: &mut egui::Ui,
    shelf_id: &str,
    theme: &crate::ui::classic::theme::BongTheme,
    playlists: &[PlaylistSummary],
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let mut needs_repaint = false;
    let card_w = 164.0;
    let gap = 14.0;
    let row_h = card_w + 48.0;

    SmoothShelf::new(shelf_id, theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, pl) in playlists.iter().take(24).enumerate() {
                    let (rep, clicked) = render_m3e_shelf_card(
                        ui,
                        "m3e_home_pl",
                        pl.id,
                        idx,
                        pl.id ^ 0x5A5A,
                        pl.artwork_url.as_deref(),
                        IconKey::Library,
                        &pl.title,
                        &pl.creator,
                        card_w,
                        row_h,
                        palette,
                        motion,
                        dt,
                        hover_tiles,
                        artwork,
                    );
                    needs_repaint |= rep;
                    if clicked {
                        actions.open_playlist_detail = Some(pl.clone());
                    }
                }
            });
        });
    needs_repaint
}

fn render_explore_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
) {
    let since = crate::ui::arrive::group(ui, "m3e_explore_group");
    m3e_vertical_scroll(ui, "m3e_explore_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 14.0;

        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for kind in [ChartKind::Top, ChartKind::Trending] {
                            let active = input.explore_state.kind == kind;
                            if m3e_pill_action_button(
                                ui,
                                i18n::chart_kind_label(lang, kind),
                                active,
                                palette.primary,
                                palette.on_primary,
                                palette.surface_container_high,
                                palette.on_surface,
                                34.0,
                            )
                            .clicked()
                            {
                                actions.select_explore_kind = Some(kind);
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        for genre in EXPLORE_GENRES {
                            let active = input.explore_state.selected_genre_id == genre.id;
                            if m3e_pill_action_button(
                                ui,
                                i18n::explore_genre_label(lang, genre),
                                active,
                                palette.primary,
                                palette.on_primary,
                                palette.surface_container_high,
                                palette.on_surface,
                                32.0,
                            )
                            .clicked()
                            {
                                actions.select_explore_genre = Some(genre.id);
                            }
                        }
                    });
                });
        });

        let tracks = input.explore_state.current_tracks().to_vec();
        crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if tracks.is_empty() {
                        ui.label(
                            RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                .font(font_body(ui.ctx(), 14.0))
                                .color(palette.on_surface_variant),
                        );
                        return;
                    }

                    // 2-column numbered chart rows: Explicit Rect Allocation + Strict Clip + Truncate.
                    let gap = 14.0;
                    let avail_w = ui.available_width().max(260.0);
                    for pair_start in (0..tracks.len()).step_by(2) {
                        let (full_row_rect, _) =
                            ui.allocate_exact_size(vec2(avail_w, 58.0), Sense::hover());
                        let (left_rect, right_rect) = split_two_column_row(full_row_rect, gap);
                        for (col, cell_rect) in [left_rect, right_rect].into_iter().enumerate() {
                            let idx = pair_start + col;
                            if idx >= tracks.len() {
                                break;
                            }
                            let track = &tracks[idx];
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt(("m3e_explore_cell", idx))
                                    .max_rect(cell_rect),
                                |ui| {
                                    ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                                    let resp = ui
                                        .interact(
                                            cell_rect,
                                            ui.id().with(("m3e_explore_click", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    let is_active = input
                                        .state
                                        .active_track
                                        .as_ref()
                                        .is_some_and(|t| t.id == track.id);
                                    if is_active || resp.hovered() {
                                        let bg = if is_active {
                                            palette.secondary_container
                                        } else {
                                            unorm_tint(palette.on_surface, 0.06)
                                        };
                                        ui.painter()
                                            .rect_filled(cell_rect, CornerRadius::same(14), bg);
                                    }

                                    ui.painter().text(
                                        pos2(cell_rect.left() + 18.0, cell_rect.center().y),
                                        Align2::CENTER_CENTER,
                                        format!("{:02}", idx + 1),
                                        font_display(ui.ctx(), 17.0),
                                        palette.tertiary,
                                    );
                                    let thumb_rect = Rect::from_center_size(
                                        pos2(cell_rect.left() + 56.0, cell_rect.center().y),
                                        vec2(42.0, 42.0),
                                    );
                                    paint_simple_thumb(
                                        ui,
                                        thumb_rect,
                                        track.artwork_url.as_deref(),
                                        input.artwork,
                                        palette,
                                    );

                                    let chip_txt = format!(
                                        "{} · {}",
                                        short_track_codec(track),
                                        format_duration_ms(track.duration_ms)
                                    );
                                    let chip_g = ui.painter().layout_no_wrap(
                                        chip_txt,
                                        FontId::monospace(10.5),
                                        palette.on_primary_container,
                                    );
                                    let chip_w = chip_g.size().x + 14.0;
                                    let chip_rect = Rect::from_center_size(
                                        pos2(
                                            (cell_rect.right() - chip_w * 0.5 - 8.0)
                                                .max(thumb_rect.right() + chip_w * 0.5 + 16.0),
                                            cell_rect.center().y,
                                        ),
                                        vec2(chip_w, 22.0),
                                    );
                                    ui.painter().rect_filled(
                                        chip_rect,
                                        CornerRadius::same(11),
                                        palette.primary_container,
                                    );
                                    ui.painter().galley(
                                        chip_rect.center() - chip_g.size() * 0.5,
                                        chip_g,
                                        palette.on_primary_container,
                                    );

                                    let text_left = thumb_rect.right() + 10.0;
                                    let text_right = (chip_rect.left() - 8.0).max(text_left + 12.0);
                                    let text_rect = Rect::from_min_max(
                                        pos2(text_left, cell_rect.top() + 9.0),
                                        pos2(text_right, cell_rect.bottom() - 9.0),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .id_salt(("m3e_explore_row", idx))
                                            .max_rect(text_rect),
                                        |ui| {
                                            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.title)
                                                        .font(font_semibold(ui.ctx(), 13.0))
                                                        .color(palette.on_surface),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.artist)
                                                        .font(font_body(ui.ctx(), 11.5))
                                                        .color(palette.on_surface_variant),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                    if resp.clicked() {
                                        actions.set_queue_and_play = Some((tracks.clone(), idx));
                                    }
                                },
                            );
                        }
                        ui.add_space(6.0);
                    }

                    if input
                        .explore_state
                        .current_page()
                        .is_some_and(|p| p.next_href.is_some())
                    {
                        ui.add_space(8.0);
                        if m3e_pill_action_button(
                            ui,
                            i18n::tr(lang, "Tải thêm", "Load more"),
                            false,
                            palette.primary,
                            palette.on_primary,
                            palette.surface_container_high,
                            palette.on_surface,
                            34.0,
                        )
                        .clicked()
                        {
                            actions.load_more_explore = true;
                        }
                    }
                });
        });
        ui.add_space(12.0);
    });
}

#[allow(clippy::too_many_arguments)]
fn render_search_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    classic: &mut ClassicShell,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
) -> Option<String> {
    let mut submit_query = None;
    let since = crate::ui::arrive::group(ui, "m3e_search_group");

    m3e_vertical_scroll(ui, "m3e_search_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 14.0;

        // Pill Search Bar (`999 px` radius) + filter chips.
        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(palette.surface_container)
                .corner_radius(CornerRadius::same(26))
                .inner_margin(Margin::symmetric(18, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(24.0, 26.0), Sense::hover());
                        vector::paint_icon(
                            ui.painter(),
                            IconKey::Search,
                            ic_r.center(),
                            17.0,
                            palette.on_surface_variant,
                        );
                        let hint = i18n::tr(
                            lang,
                            "Tìm bài hát, nghệ sĩ, playlist...",
                            "Search tracks, artists, playlists...",
                        );
                        let resp = ui.add(
                            TextEdit::singleline(&mut classic.search_bar.query_input)
                                .hint_text(hint)
                                .font(font_body(ui.ctx(), 15.0))
                                .frame(false)
                                .desired_width((ui.available_width() - 120.0).max(160.0)),
                        );
                        if classic.search_bar.focus_requested {
                            resp.request_focus();
                            classic.search_bar.focus_requested = false;
                        }
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if m3e_pill_action_button(
                                ui,
                                i18n::nav_label(lang, NavDestination::Search),
                                true,
                                palette.primary,
                                palette.on_primary,
                                palette.primary,
                                palette.on_primary,
                                32.0,
                            )
                            .clicked()
                                || ((resp.lost_focus() || resp.has_focus()) && enter)
                            {
                                let trimmed = classic.search_bar.query_input.trim().to_string();
                                if !trimmed.is_empty() {
                                    submit_query = Some(trimmed);
                                }
                            }
                        });
                    });
                });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for tab in SearchTab::ALL {
                    let active = input.search_state.active_tab == tab;
                    if m3e_pill_action_button(
                        ui,
                        i18n::search_tab_label(lang, tab),
                        active,
                        palette.primary,
                        palette.on_primary,
                        palette.surface_container_high,
                        palette.on_surface,
                        32.0,
                    )
                    .clicked()
                    {
                        actions.select_search_tab = Some(tab);
                    }
                }
            });
        });

        let top = input
            .search_state
            .results
            .top_track
            .as_ref()
            .or_else(|| input.search_state.results.tracks.first())
            .cloned();

        if let Some(top_track) = top {
            crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(palette.primary_container)
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(i18n::m3e_text(lang, M3eTextKey::TopResult))
                                .font(font_medium(ui.ctx(), 12.0))
                                .color(palette.on_primary_container),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let (tr_r, _) =
                                ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                            paint_simple_thumb(
                                ui,
                                tr_r,
                                top_track.artwork_url.as_deref(),
                                input.artwork,
                                palette,
                            );
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&top_track.title)
                                        .font(font_display(ui.ctx(), 20.0))
                                        .color(palette.on_primary_container),
                                );
                                ui.label(
                                    RichText::new(&top_track.artist)
                                        .font(font_body(ui.ctx(), 13.5))
                                        .color(unorm_tint(palette.on_primary_container, 0.85)),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if m3e_pill_action_button(
                                    ui,
                                    i18n::tr(lang, "Phát ngay", "Play"),
                                    true,
                                    palette.tertiary,
                                    palette.on_tertiary,
                                    palette.tertiary,
                                    palette.on_tertiary,
                                    38.0,
                                )
                                .clicked()
                                {
                                    actions.set_queue_and_play = Some((vec![top_track], 0));
                                }
                            });
                        });
                    });
            });
        }

        let tracks = input.search_state.results.tracks.clone();
        let playlists = input.search_state.results.playlists.clone();
        let artists = input.search_state.results.artists.clone();

        crate::ui::arrive::item(ui, since, 2, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let show_tracks = matches!(
                        input.search_state.active_tab,
                        SearchTab::All | SearchTab::Tracks
                    );
                    let show_playlists = matches!(
                        input.search_state.active_tab,
                        SearchTab::All | SearchTab::Playlists
                    );
                    let show_artists = matches!(
                        input.search_state.active_tab,
                        SearchTab::All | SearchTab::Artists
                    );

                    if show_tracks && !tracks.is_empty() {
                        render_spacious_track_rows(
                            ui,
                            &tracks,
                            input.state.active_track.as_ref().map(|t| t.id),
                            palette,
                            input.artwork,
                            actions,
                            "m3e_search_tracks",
                        );
                    }
                    if show_playlists && !playlists.is_empty() {
                        ui.add_space(8.0);
                        render_playlist_rows(
                            ui,
                            &playlists,
                            palette,
                            input.artwork,
                            actions,
                            "m3e_search_pl",
                        );
                    }
                    if show_artists && !artists.is_empty() {
                        ui.add_space(8.0);
                        render_artist_rows(
                            ui,
                            &artists,
                            palette,
                            input.artwork,
                            actions,
                            "m3e_search_art",
                        );
                    }
                    if tracks.is_empty() && playlists.is_empty() && artists.is_empty() {
                        ui.label(
                            RichText::new(i18n::tr(
                                lang,
                                "Nhập từ khóa để tìm nhạc trên SoundCloud",
                                "Type a query to search SoundCloud",
                            ))
                            .font(font_body(ui.ctx(), 14.0))
                            .color(palette.on_surface_variant),
                        );
                    }
                    if input.search_state.active_next_href().is_some() {
                        ui.add_space(8.0);
                        if m3e_pill_action_button(
                            ui,
                            i18n::tr(lang, "Tải thêm", "Load more"),
                            false,
                            palette.primary,
                            palette.on_primary,
                            palette.surface_container_high,
                            palette.on_surface,
                            34.0,
                        )
                        .clicked()
                        {
                            actions.load_more_search = Some(input.search_state.active_tab);
                        }
                    }
                });
        });
        ui.add_space(12.0);
    });

    submit_query
}

#[allow(clippy::too_many_arguments)]
fn render_library_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    classic: &mut ClassicShell,
    reset_scroll: bool,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
) {
    let since = crate::ui::arrive::group(ui, "m3e_library_group");
    m3e_vertical_scroll(ui, "m3e_library_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 14.0;

        let subtabs = [
            (LibrarySubTab::Liked, i18n::tr(lang, "Đã thích", "Liked")),
            (LibrarySubTab::History, i18n::tr(lang, "Lịch sử", "History")),
            (
                LibrarySubTab::Downloads,
                i18n::tr(lang, "Đã tải xuống", "Downloads"),
            ),
            (LibrarySubTab::Playlists, "Playlist"),
            (
                LibrarySubTab::Followings,
                i18n::tr(lang, "Đang theo dõi", "Following"),
            ),
        ];

        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (sub, lbl) in subtabs {
                    let active = classic.library_subtab == sub;
                    if m3e_pill_action_button(
                        ui,
                        lbl,
                        active,
                        palette.primary,
                        palette.on_primary,
                        palette.surface_container_high,
                        palette.on_surface,
                        34.0,
                    )
                    .clicked()
                    {
                        classic.library_subtab = sub;
                        actions.switch_library_subtab = Some(sub);
                    }
                }
            });
        });

        crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    let tracks_for_play_all: Vec<Track> = match classic.library_subtab {
                        LibrarySubTab::Liked => input.liked_tracks.to_vec(),
                        LibrarySubTab::History => {
                            input.history.iter().map(|h| h.to_track()).collect()
                        }
                        LibrarySubTab::Downloads => {
                            input.downloads.items.iter().map(|d| d.to_track()).collect()
                        }
                        LibrarySubTab::Playlists | LibrarySubTab::Followings => Vec::new(),
                    };

                    ui.horizontal(|ui| {
                        let title = subtabs
                            .iter()
                            .find(|(s, _)| *s == classic.library_subtab)
                            .map_or("Library", |(_, l)| *l);
                        ui.label(
                            RichText::new(title)
                                .font(font_display(ui.ctx(), 20.0))
                                .color(palette.on_surface),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !tracks_for_play_all.is_empty()
                                && m3e_pill_action_button(
                                    ui,
                                    i18n::m3e_text(lang, M3eTextKey::PlayAll),
                                    true,
                                    palette.primary,
                                    palette.on_primary,
                                    palette.primary,
                                    palette.on_primary,
                                    34.0,
                                )
                                .clicked()
                            {
                                actions.set_queue_and_play =
                                    Some((tracks_for_play_all.clone(), 0));
                            }
                        });
                    });
                    ui.add_space(10.0);

                    match classic.library_subtab {
                        LibrarySubTab::Liked | LibrarySubTab::History | LibrarySubTab::Downloads => {
                            if tracks_for_play_all.is_empty() {
                                ui.label(
                                    RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                );
                            } else {
                                render_spacious_track_rows(
                                    ui,
                                    &tracks_for_play_all,
                                    input.state.active_track.as_ref().map(|t| t.id),
                                    palette,
                                    input.artwork,
                                    actions,
                                    "m3e_lib_tracks",
                                );
                            }
                        }
                        LibrarySubTab::Playlists => {
                            let pls = input.account.playlists.items.clone();
                            if pls.is_empty() {
                                ui.label(
                                    RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                );
                            } else {
                                render_playlist_rows(
                                    ui,
                                    &pls,
                                    palette,
                                    input.artwork,
                                    actions,
                                    "m3e_lib_pl",
                                );
                            }
                        }
                        LibrarySubTab::Followings => {
                            let arts = input.account.followings.items.clone();
                            if arts.is_empty() {
                                ui.label(
                                    RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                );
                            } else {
                                render_artist_rows(
                                    ui,
                                    &arts,
                                    palette,
                                    input.artwork,
                                    actions,
                                    "m3e_lib_art",
                                );
                            }
                        }
                    }
                });
        });
        ui.add_space(12.0);
    });
}

#[allow(clippy::too_many_arguments)]
fn render_playlist_detail_view(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    page: &crate::ui::state::PlaylistPageState,
    input: &mut ClassicFrameInput<'_>,
    reset_scroll: bool,
    actions: &mut ViewsActions,
) {
    let since = crate::ui::arrive::group(ui, ("m3e_pl_detail", page.playlist.id));
    m3e_vertical_scroll(ui, "m3e_pl_detail_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 14.0;

        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(palette.primary_container)
                .corner_radius(card_r)
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if m3e_pill_action_button(
                            ui,
                            i18n::tr(lang, "Quay lại", "Back"),
                            false,
                            palette.primary,
                            palette.on_primary,
                            unorm_tint(palette.on_primary_container, 0.14),
                            palette.on_primary_container,
                            32.0,
                        )
                        .clicked()
                        {
                            actions.close_playlist_page = true;
                        }
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&page.playlist.title)
                                    .font(font_display(ui.ctx(), 22.0))
                                    .color(palette.on_primary_container),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} {}",
                                    page.playlist.creator,
                                    page.tracks.len(),
                                    i18n::tr(lang, "bài hát", "tracks")
                                ))
                                .font(font_body(ui.ctx(), 13.0))
                                .color(unorm_tint(palette.on_primary_container, 0.85)),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !page.tracks.is_empty()
                                && m3e_pill_action_button(
                                    ui,
                                    i18n::m3e_text(lang, M3eTextKey::PlayAll),
                                    true,
                                    palette.tertiary,
                                    palette.on_tertiary,
                                    palette.tertiary,
                                    palette.on_tertiary,
                                    36.0,
                                )
                                .clicked()
                            {
                                actions.set_queue_and_play = Some((page.tracks.clone(), 0));
                            }
                        });
                    });
                });
        });

        crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    render_spacious_track_rows(
                        ui,
                        &page.tracks,
                        input.state.active_track.as_ref().map(|t| t.id),
                        palette,
                        input.artwork,
                        actions,
                        "m3e_pl_tracks",
                    );
                });
        });
        ui.add_space(12.0);
    });
}

#[allow(clippy::too_many_arguments)]
fn render_artist_detail_view(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    card_r: CornerRadius,
    page: &crate::ui::state::ArtistPageState,
    input: &mut ClassicFrameInput<'_>,
    reset_scroll: bool,
    actions: &mut ViewsActions,
) {
    let since = crate::ui::arrive::group(ui, ("m3e_art_detail", page.artist.id));
    m3e_vertical_scroll(ui, "m3e_art_detail_scroll", reset_scroll, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 14.0;

        crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(palette.primary_container)
                .corner_radius(card_r)
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if m3e_pill_action_button(
                            ui,
                            i18n::tr(lang, "Quay lại", "Back"),
                            false,
                            palette.primary,
                            palette.on_primary,
                            unorm_tint(palette.on_primary_container, 0.14),
                            palette.on_primary_container,
                            32.0,
                        )
                        .clicked()
                        {
                            actions.close_artist_page = true;
                        }
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&page.artist.username)
                                    .font(font_display(ui.ctx(), 22.0))
                                    .color(palette.on_primary_container),
                            );
                            if let Some(bio) = &page.bio {
                                ui.label(
                                    RichText::new(bio.lines().next().unwrap_or(""))
                                        .font(font_body(ui.ctx(), 12.5))
                                        .color(unorm_tint(palette.on_primary_container, 0.85)),
                                );
                            }
                        });
                    });
                });
        });

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for tab in ArtistSubTab::ALL {
                let active = page.active_tab == tab;
                if m3e_pill_action_button(
                    ui,
                    i18n::artist_subtab_label(lang, tab),
                    active,
                    palette.primary,
                    palette.on_primary,
                    palette.surface_container_high,
                    palette.on_surface,
                    32.0,
                )
                .clicked()
                {
                    actions.select_artist_tab = Some(tab);
                }
            }
        });

        crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if page.active_tab == ArtistSubTab::Playlists {
                        render_playlist_rows(
                            ui,
                            &page.playlists.items,
                            palette,
                            input.artwork,
                            actions,
                            "m3e_art_pl",
                        );
                    } else {
                        let tracks = page.active_tracks();
                        render_spacious_track_rows(
                            ui,
                            tracks,
                            input.state.active_track.as_ref().map(|t| t.id),
                            palette,
                            input.artwork,
                            actions,
                            "m3e_art_tracks",
                        );
                    }
                });
        });
        ui.add_space(12.0);
    });
}

fn render_spacious_track_rows(
    ui: &mut egui::Ui,
    tracks: &[Track],
    active_track_id: Option<u64>,
    palette: &M3ePalette,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    id_salt: &str,
) {
    ui.spacing_mut().item_spacing.y = 6.0;
    for (idx, track) in tracks.iter().enumerate() {
        let is_active = active_track_id == Some(track.id);
        let row_w = ui.available_width().max(60.0);
        let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            actions.set_queue_and_play = Some((tracks.to_vec(), idx));
        }
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        let bg = if is_active {
            palette.secondary_container
        } else if resp.hovered() {
            unorm_tint(palette.on_surface, 0.06)
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::same(14), bg);
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        paint_simple_thumb(ui, thumb_rect, track.artwork_url.as_deref(), artwork, palette);

        let dur_g = ui.painter().layout_no_wrap(
            format_duration_ms(track.duration_ms),
            FontId::monospace(11.5),
            palette.on_surface_variant,
        );
        let dur_x = (row_rect.right() - 12.0 - dur_g.size().x).max(thumb_rect.right() + 40.0);
        ui.painter().galley(
            pos2(dur_x, row_rect.center().y - dur_g.size().y * 0.5),
            dur_g,
            palette.on_surface_variant,
        );

        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 8.0),
            pos2((dur_x - 10.0).max(thumb_rect.right() + 24.0), row_rect.bottom() - 8.0),
        );
        ui.scope_builder(
            UiBuilder::new().id_salt((id_salt, idx)).max_rect(text_rect),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.title)
                            .font(font_semibold(ui.ctx(), 13.0))
                            .color(if is_active {
                                palette.on_secondary_container
                            } else {
                                palette.on_surface
                            }),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.artist)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(if is_active {
                                palette.on_secondary_container
                            } else {
                                palette.on_surface_variant
                            }),
                    )
                    .truncate(),
                );
            },
        );
    }
}

fn render_playlist_rows(
    ui: &mut egui::Ui,
    playlists: &[PlaylistSummary],
    palette: &M3ePalette,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    id_salt: &str,
) {
    for (idx, pl) in playlists.iter().enumerate() {
        let row_w = ui.available_width().max(60.0);
        let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            actions.open_playlist_detail = Some(pl.clone());
        }
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        if resp.hovered() {
            ui.painter().rect_filled(
                row_rect,
                CornerRadius::same(14),
                unorm_tint(palette.on_surface, 0.06),
            );
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        paint_simple_thumb(ui, thumb_rect, pl.artwork_url.as_deref(), artwork, palette);
        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 8.0),
            pos2(row_rect.right() - 12.0, row_rect.bottom() - 8.0),
        );
        ui.scope_builder(
            UiBuilder::new().id_salt((id_salt, idx)).max_rect(text_rect),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.add(
                    egui::Label::new(
                        RichText::new(&pl.title)
                            .font(font_semibold(ui.ctx(), 13.0))
                            .color(palette.on_surface),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&pl.creator)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(palette.on_surface_variant),
                    )
                    .truncate(),
                );
            },
        );
    }
}

fn render_artist_rows(
    ui: &mut egui::Ui,
    artists: &[ArtistSummary],
    palette: &M3ePalette,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    id_salt: &str,
) {
    for (idx, art) in artists.iter().enumerate() {
        let row_w = ui.available_width().max(60.0);
        let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            actions.open_artist_detail = Some(art.clone());
        }
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        if resp.hovered() {
            ui.painter().rect_filled(
                row_rect,
                CornerRadius::same(14),
                unorm_tint(palette.on_surface, 0.06),
            );
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        paint_simple_thumb(ui, thumb_rect, art.avatar_url.as_deref(), artwork, palette);
        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 8.0),
            pos2(row_rect.right() - 12.0, row_rect.bottom() - 8.0),
        );
        ui.scope_builder(
            UiBuilder::new().id_salt((id_salt, idx)).max_rect(text_rect),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.add(
                    egui::Label::new(
                        RichText::new(&art.username)
                            .font(font_semibold(ui.ctx(), 13.5))
                            .color(palette.on_surface),
                    )
                    .truncate(),
                );
            },
        );
    }
}

fn paint_simple_thumb(
    ui: &mut egui::Ui,
    rect: Rect,
    url: Option<&str>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) {
    let rounding = CornerRadius::same(10);
    let tex_id = url.and_then(|u| artwork.get_or_request(ui.ctx(), u));
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, rect.size()))
            .corner_radius(rounding)
            .paint_at(ui, rect);
    } else {
        ui.painter()
            .rect_filled(rect, rounding, palette.surface_container_highest);
        vector::paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            rect.center(),
            16.0,
            palette.on_surface_variant,
        );
    }
}

fn short_track_codec(track: &Track) -> &'static str {
    if track.transcodings.iter().any(|t| {
        t.mime_type.to_ascii_lowercase().contains("opus")
            || t.preset
                .as_deref()
                .is_some_and(|p| p.to_ascii_lowercase().contains("opus"))
    }) {
        "OPUS"
    } else if track
        .transcodings
        .iter()
        .any(|t| t.mime_type.to_ascii_lowercase().contains("mpeg"))
    {
        "MP3"
    } else if track
        .transcodings
        .iter()
        .any(|t| t.protocol == StreamProtocol::Hls)
    {
        "HLS"
    } else {
        "AAC"
    }
}

pub(super) fn card_corner_radius(config: &bong::config::M3eConfig) -> CornerRadius {
    let r = if config.card_radius_px.is_finite() {
        config
            .card_radius_px
            .clamp(M3E_CARD_RADIUS_MIN, M3E_CARD_RADIUS_MAX)
    } else {
        28.0
    };
    CornerRadius::same(r.round() as u8)
}

fn is_m3e_page_initial_loading(dest: M3eDestination, input: &ClassicFrameInput<'_>) -> bool {
    if let Some(p) = input.playlist_page {
        (p.is_initial_loading || p.is_hydrating_more) && p.tracks.is_empty()
    } else if let Some(p) = input.artist_page {
        (p.is_profile_loading || p.top_tracks.loading) && p.top_tracks.items.is_empty()
    } else {
        match dest {
            M3eDestination::Bento => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && input.home_feed.quick_picks.is_empty()
                    && input.home_feed.mixed_selections.is_empty()
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_current()
                    && input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Search => {
                (input.is_searching || input.search_state.is_loading_any())
                    && input.search_state.results.tracks.is_empty()
                    && input.search_state.results.playlists.is_empty()
                    && input.search_state.results.artists.is_empty()
            }
            M3eDestination::Library => {
                input.account.is_busy()
                    && input.liked_tracks.is_empty()
                    && input.history.is_empty()
            }
        }
    }
}

fn is_m3e_background_loading(dest: M3eDestination, input: &ClassicFrameInput<'_>) -> bool {
    if let Some(p) = input.playlist_page {
        p.is_loading_any() && !p.tracks.is_empty()
    } else if let Some(p) = input.artist_page {
        p.is_loading_any() && !p.top_tracks.items.is_empty()
    } else {
        match dest {
            M3eDestination::Bento => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && (!input.home_feed.quick_picks.is_empty()
                        || !input.home_feed.mixed_selections.is_empty())
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_any()
                    && !input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Search => {
                (input.is_searching || input.search_state.is_loading_any())
                    && (!input.search_state.results.tracks.is_empty()
                        || !input.search_state.results.playlists.is_empty()
                        || !input.search_state.results.artists.is_empty())
            }
            M3eDestination::Library => {
                input.account.is_busy()
                    && (!input.liked_tracks.is_empty() || !input.history.is_empty())
            }
        }
    }
}

fn render_m3e_loading_skeleton(ui: &mut egui::Ui, palette: &M3ePalette, card_r: CornerRadius) {
    let card_rect = ui.available_rect_before_wrap();
    Frame::new()
        .fill(unorm_tint(palette.surface_container_low, 0.90))
        .corner_radius(card_r)
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let w = ui.available_width().max(240.0);

            let (hdr_rect, _) =
                ui.allocate_exact_size(vec2((w * 0.42).clamp(160.0, 320.0), 28.0), Sense::hover());
            controls::m3e_skeleton_rect(ui, hdr_rect, CornerRadius::same(14), true, palette);
            ui.add_space(18.0);

            let gap = 14.0;
            let card_dim = ((w - gap * 4.0) / 5.0).clamp(72.0, 150.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for _ in 0..5 {
                    let (c_rect, _) =
                        ui.allocate_exact_size(vec2(card_dim, card_dim), Sense::hover());
                    controls::m3e_skeleton_rect(ui, c_rect, CornerRadius::same(20), true, palette);
                }
            });
            ui.add_space(22.0);

            ui.spacing_mut().item_spacing.y = 8.0;
            for _ in 0..5 {
                let (row_rect, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
                let thumb_rect = Rect::from_min_size(
                    pos2(row_rect.left(), row_rect.center().y - 21.0),
                    vec2(42.0, 42.0),
                );
                controls::m3e_skeleton_rect(ui, thumb_rect, CornerRadius::same(10), true, palette);

                let text_left = thumb_rect.right() + 14.0;
                let title_w = (w * 0.44).clamp(100.0, 300.0);
                let sub_w = (w * 0.26).clamp(70.0, 180.0);
                let title_rect = Rect::from_min_size(
                    pos2(text_left, row_rect.center().y - 14.0),
                    vec2(title_w, 13.0),
                );
                let sub_rect = Rect::from_min_size(
                    pos2(text_left, row_rect.center().y + 4.0),
                    vec2(sub_w, 10.0),
                );
                controls::m3e_skeleton_rect(ui, title_rect, CornerRadius::same(6), true, palette);
                controls::m3e_skeleton_rect(ui, sub_rect, CornerRadius::same(5), true, palette);
            }
        });

    if card_rect.is_positive() {
        controls::m3e_buffer_loader(
            ui.painter(),
            card_rect.center(),
            48.0,
            true,
            ui.input(|i| i.time),
            palette,
        );
    }
}

#[derive(Clone, Copy)]
pub(super) enum WindowCtrlKind {
    Fullscreen,
    Minimize,
    Maximize,
    Close,
}

pub(super) fn render_window_ctrl_button(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    kind: WindowCtrlKind,
    window_maximized: bool,
    window_fullscreen: bool,
    win_actions: &mut WindowActions,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let down = resp.is_pointer_button_down_on();

    if hovered || down {
        let fill = match kind {
            WindowCtrlKind::Close => {
                if down {
                    Color32::from_rgb(0xB8, 0x0F, 0x1D)
                } else {
                    Color32::from_rgb(0xE8, 0x11, 0x23)
                }
            }
            WindowCtrlKind::Fullscreen | WindowCtrlKind::Minimize | WindowCtrlKind::Maximize => {
                unorm_tint(palette.on_surface, if down { 0.14 } else { 0.08 })
            }
        };
        ui.painter().circle_filled(rect.center(), 14.0, fill);
    }

    let fg = match kind {
        WindowCtrlKind::Close if hovered || down => Color32::WHITE,
        _ => palette.on_surface_variant,
    };
    let c = rect.center();
    let stroke = Stroke::new(1.2_f32, fg);
    match kind {
        WindowCtrlKind::Fullscreen => {
            let icon = if window_fullscreen {
                IconKey::FullscreenExit
            } else {
                IconKey::FullscreenEnter
            };
            vector::paint_icon(ui.painter(), icon, c, 13.0, fg);
        }
        WindowCtrlKind::Minimize => {
            ui.painter()
                .line_segment([pos2(c.x - 4.5, c.y), pos2(c.x + 4.5, c.y)], stroke);
        }
        WindowCtrlKind::Maximize => {
            if window_maximized {
                let front =
                    Rect::from_min_max(pos2(c.x - 4.5, c.y - 2.5), pos2(c.x + 2.5, c.y + 4.5));
                ui.painter()
                    .rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Middle);
                ui.painter()
                    .line_segment([pos2(c.x - 2.5, c.y - 4.5), pos2(c.x + 4.5, c.y - 4.5)], stroke);
                ui.painter()
                    .line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 2.5)], stroke);
            } else {
                let sq =
                    Rect::from_min_max(pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 4.5));
                ui.painter()
                    .rect_stroke(sq, CornerRadius::same(2), stroke, StrokeKind::Middle);
            }
        }
        WindowCtrlKind::Close => {
            ui.painter().line_segment(
                [pos2(c.x - 4.0, c.y - 4.0), pos2(c.x + 4.0, c.y + 4.0)],
                stroke,
            );
            ui.painter().line_segment(
                [pos2(c.x + 4.0, c.y - 4.0), pos2(c.x - 4.0, c.y + 4.0)],
                stroke,
            );
        }
    }

    if resp.clicked() {
        match kind {
            WindowCtrlKind::Fullscreen => win_actions.toggle_fullscreen = true,
            WindowCtrlKind::Minimize => win_actions.minimize = true,
            WindowCtrlKind::Maximize => win_actions.toggle_maximize = true,
            WindowCtrlKind::Close => win_actions.close = true,
        }
    }
}

fn map_wallpaper_error(err: &WallpaperError) -> M3eTextKey {
    match err {
        WallpaperError::EmptyPath | WallpaperError::UnsafePath | WallpaperError::NotRegularFile => {
            M3eTextKey::WallpaperErrInvalidPath
        }
        WallpaperError::UnsupportedExtension(_) => M3eTextKey::WallpaperErrUnsupportedFormat,
        WallpaperError::TooLarge { .. } => M3eTextKey::WallpaperErrTooLarge,
        WallpaperError::Io(_) | WallpaperError::Decode(_) => M3eTextKey::WallpaperErrLoadFailed,
    }
}

fn aspect_fill_uv(viewport: Vec2, tex_size: Vec2) -> Rect {
    if !viewport.x.is_finite()
        || !viewport.y.is_finite()
        || !tex_size.x.is_finite()
        || !tex_size.y.is_finite()
        || viewport.x <= 0.0
        || viewport.y <= 0.0
        || tex_size.x <= 0.0
        || tex_size.y <= 0.0
    {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let view_aspect = viewport.x / viewport.y;
    let tex_aspect = tex_size.x / tex_size.y;
    if tex_aspect > view_aspect {
        let u_span = (view_aspect / tex_aspect).clamp(0.0, 1.0);
        let u0 = (1.0 - u_span) * 0.5;
        Rect::from_min_max(pos2(u0, 0.0), pos2(u0 + u_span, 1.0))
    } else {
        let v_span = (tex_aspect / view_aspect).clamp(0.0, 1.0);
        let v0 = (1.0 - v_span) * 0.5;
        Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v0 + v_span))
    }
}

fn has_m3e_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_display".into()))
    })
}

fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("bold".into()))
    })
}

pub(super) fn font_display(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_display(size)
    } else if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_semibold(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_semibold(size)
    } else if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_medium(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_medium(size)
    } else if has_custom_fonts(ctx) {
        medium(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_body(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_body(size)
    } else if has_custom_fonts(ctx) {
        regular(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn apply_m3e_style(ctx: &egui::Context, palette: &M3ePalette, is_dark: bool) {
    let mut style = (*ctx.style()).clone();
    style.visuals = if is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.visuals.dark_mode = is_dark;
    style.visuals.panel_fill = palette.bg_base;
    style.visuals.window_fill = palette.surface_container;
    style.visuals.extreme_bg_color = palette.surface_container_low;
    style.visuals.faint_bg_color = palette.surface_container_high;
    style.visuals.code_bg_color = palette.surface_container_high;
    style.visuals.override_text_color = Some(palette.on_surface);
    style.visuals.error_fg_color = palette.error;
    style.visuals.warn_fg_color = palette.primary;

    style.visuals.window_shadow = Shadow::NONE;
    style.visuals.popup_shadow = Shadow::NONE;
    style.visuals.window_stroke = Stroke::NONE;
    style.visuals.window_corner_radius = CornerRadius::same(22);
    style.visuals.menu_corner_radius = CornerRadius::same(16);
    style.visuals.slider_trailing_fill = true;

    style.visuals.selection.bg_fill = unorm_tint(palette.primary, 0.28);
    style.visuals.selection.stroke = Stroke::NONE;

    let scroll_handle = palette.on_surface_variant;
    let w = &mut style.visuals.widgets;
    w.noninteractive.bg_fill = palette.surface_container;
    w.noninteractive.weak_bg_fill = palette.surface_container_low;
    w.noninteractive.bg_stroke = Stroke::NONE;
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.noninteractive.corner_radius = CornerRadius::same(16);

    w.inactive.bg_fill = palette.surface_container_high;
    w.inactive.weak_bg_fill = palette.surface_container;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.inactive.corner_radius = CornerRadius::same(16);

    w.hovered.bg_fill = palette.secondary_container;
    w.hovered.weak_bg_fill = palette.secondary_container;
    w.hovered.bg_stroke = Stroke::NONE;
    w.hovered.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.hovered.corner_radius = CornerRadius::same(16);
    w.hovered.expansion = 0.0;

    w.active.bg_fill = palette.primary_container;
    w.active.weak_bg_fill = palette.primary_container;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.active.corner_radius = CornerRadius::same(16);
    w.active.expansion = 0.0;

    w.open.bg_fill = palette.secondary_container;
    w.open.weak_bg_fill = palette.secondary_container;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0_f32, scroll_handle);

    style.spacing.item_spacing = vec2(10.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 7.0);
    style.spacing.slider_rail_height = 4.0;
    style.interaction.selectable_labels = false;

    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 11.0;
    scroll.floating_width = 6.0;
    scroll.floating_allocated_width = 0.0;
    scroll.handle_min_length = 28.0;
    scroll.bar_inner_margin = 4.0;
    scroll.bar_outer_margin = 5.0;
    scroll.dormant_handle_opacity = 0.0;
    scroll.active_handle_opacity = 0.58;
    scroll.interact_handle_opacity = 0.90;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.0;
    scroll.foreground_color = true;
    style.spacing.scroll = scroll;

    style
        .text_styles
        .insert(egui::TextStyle::Heading, font_display(ctx, 20.0));
    style
        .text_styles
        .insert(egui::TextStyle::Body, font_body(ctx, 14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font_medium(ctx, 13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, font_body(ctx, 12.0));
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );

    ctx.set_style(style);
}

fn merge_player_actions(a: PlayerBarActions, b: PlayerBarActions) -> PlayerBarActions {
    PlayerBarActions {
        toggle_pause: a.toggle_pause || b.toggle_pause,
        prev: a.prev || b.prev,
        next: a.next || b.next,
        toggle_shuffle: a.toggle_shuffle || b.toggle_shuffle,
        cycle_repeat: a.cycle_repeat || b.cycle_repeat,
        seek_commit_ms: b.seek_commit_ms.or(a.seek_commit_ms),
        seek_preview_ms: b.seek_preview_ms.or(a.seek_preview_ms),
        set_volume: b.set_volume.or(a.set_volume),
        toggle_like_track: b.toggle_like_track.or(a.toggle_like_track),
        open_artist: b.open_artist.or(a.open_artist),
        copy_url: b.copy_url.or(a.copy_url),
        open_external_url: b.open_external_url.or(a.open_external_url),
        toggle_queue_drawer: a.toggle_queue_drawer || b.toggle_queue_drawer,
        toggle_now_playing: a.toggle_now_playing || b.toggle_now_playing,
        toggle_mini_player: a.toggle_mini_player || b.toggle_mini_player,
        download_track: b.download_track.or(a.download_track),
        cancel_download: b.cancel_download.or(a.cancel_download),
        remove_download: b.remove_download.or(a.remove_download),
        reveal_download: b.reveal_download.or(a.reveal_download),
    }
}

fn merge_views_actions(a: ViewsActions, b: ViewsActions) -> ViewsActions {
    ViewsActions {
        set_queue_and_play: b.set_queue_and_play.or(a.set_queue_and_play),
        play_next: b.play_next.or(a.play_next),
        enqueue: b.enqueue.or(a.enqueue),
        copy_url: b.copy_url.or(a.copy_url),
        toggle_like: b.toggle_like.or(a.toggle_like),
        play_queue_index: b.play_queue_index.or(a.play_queue_index),
        remove_queue_index: b.remove_queue_index.or(a.remove_queue_index),
        reorder_queue: b.reorder_queue.or(a.reorder_queue),
        insert_queue_at: b.insert_queue_at.or(a.insert_queue_at),
        clear_queue: a.clear_queue || b.clear_queue,
        clear_cache: a.clear_cache || b.clear_cache,
        play_history_entry: b.play_history_entry.or(a.play_history_entry),
        refresh_history: a.refresh_history || b.refresh_history,
        switch_library_subtab: b.switch_library_subtab.or(a.switch_library_subtab),
        select_explore_vibe: b.select_explore_vibe.or(a.select_explore_vibe),
        select_explore_kind: b.select_explore_kind.or(a.select_explore_kind),
        select_explore_genre: b.select_explore_genre.or(a.select_explore_genre),
        load_more_explore: a.load_more_explore || b.load_more_explore,
        select_search_tab: b.select_search_tab.or(a.select_search_tab),
        load_more_search: b.load_more_search.or(a.load_more_search),
        select_artist_tab: b.select_artist_tab.or(a.select_artist_tab),
        load_more_artist_tab: b.load_more_artist_tab.or(a.load_more_artist_tab),
        clear_error: a.clear_error || b.clear_error,
        set_crossfade_ms: b.set_crossfade_ms.or(a.set_crossfade_ms),
        set_crossfade_style: b.set_crossfade_style.or(a.set_crossfade_style),
        set_volume: b.set_volume.or(a.set_volume),
        set_auto_radio_enabled: b.set_auto_radio_enabled.or(a.set_auto_radio_enabled),
        set_instant_pause: b.set_instant_pause.or(a.set_instant_pause),
        save_dsp_config: a.save_dsp_config || b.save_dsp_config,
        go_search: a.go_search || b.go_search,
        open_artist_detail: b.open_artist_detail.or(a.open_artist_detail),
        open_artist_by_name: b.open_artist_by_name.or(a.open_artist_by_name),
        open_playlist_detail: b.open_playlist_detail.or(a.open_playlist_detail),
        close_playlist_page: a.close_playlist_page || b.close_playlist_page,
        close_search_detail: a.close_search_detail || b.close_search_detail,
        close_artist_page: a.close_artist_page || b.close_artist_page,
        enqueue_all: b.enqueue_all.or(a.enqueue_all),
        reload_page: a.reload_page || b.reload_page,
        toggle_pause: a.toggle_pause || b.toggle_pause,
        prev: a.prev || b.prev,
        next: a.next || b.next,
        download_track: b.download_track.or(a.download_track),
        cancel_download: b.cancel_download.or(a.cancel_download),
        cancel_all_downloads: a.cancel_all_downloads || b.cancel_all_downloads,
        remove_download: b.remove_download.or(a.remove_download),
        reveal_download: b.reveal_download.or(a.reveal_download),
        download_playlist_tracks: b.download_playlist_tracks.or(a.download_playlist_tracks),
        open_downloads_dir: a.open_downloads_dir || b.open_downloads_dir,
        clear_all_downloads: a.clear_all_downloads || b.clear_all_downloads,
        start_signin_webview: a.start_signin_webview || b.start_signin_webview,
        submit_manual_token: b.submit_manual_token.or(a.submit_manual_token),
        sign_out: a.sign_out || b.sign_out,
        sync_account: a.sync_account || b.sync_account,
        open_my_profile: a.open_my_profile || b.open_my_profile,
        toggle_feed_reposts: a.toggle_feed_reposts || b.toggle_feed_reposts,
        load_more_feed: a.load_more_feed || b.load_more_feed,
        load_more_my_likes: a.load_more_my_likes || b.load_more_my_likes,
        load_more_my_playlists: a.load_more_my_playlists || b.load_more_my_playlists,
        load_more_my_followings: a.load_more_my_followings || b.load_more_my_followings,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use bong::audio::AudioState;
    use bong::models::{CrossfadeStyle, PlaylistSummary, RepeatMode};
    use egui::Shape;

    use super::*;
    use crate::cache;
    use crate::ui::artwork::ArtworkCache;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::seek_wheel::SeekWheel;
    use crate::ui::state::{
        AccountUiState, DownloadsUiState, ExploreState, FeedState, HomeFeedState, PlaylistPageState,
        SearchState,
    };
    use crate::ui::volume_wheel::VolumeWheel;
    use crate::ui::wallpaper::WallpaperBackdrop;

    fn sample_audio_state() -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Arc::from([]),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            last_error: None,
        }
    }

    fn collect_rendered_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(shape: &Shape, acc: &mut String) {
            match shape {
                Shape::Text(t) => {
                    acc.push_str(&t.galley.job.text);
                    acc.push('\n');
                }
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, acc);
                    }
                }
                _ => {}
            }
        }
        let mut out = String::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn palette_memo_cache_skips_recompute_when_inputs_unchanged_and_updates_on_change() {
        let mut cache = PaletteMemoCache::new();
        assert_eq!(cache.recompute_count(), 0);

        let k1 = PaletteCacheKey {
            seed: DEFAULT_M3E_SEED,
            preset: None,
            scheme: M3eColorScheme::Expressive,
            contrast: M3eContrast::Standard,
            is_dark: true,
        };
        let p1 = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(*cache.current(), p1);

        let p1_again = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(p1_again, p1);

        let k2 = PaletteCacheKey {
            seed: [0x44, 0x88, 0xEE],
            ..k1
        };
        let p2 = *cache.get_or_update(k2);
        assert_eq!(cache.recompute_count(), 2);
        assert_ne!(p2.primary, p1.primary);

        let k3 = PaletteCacheKey {
            preset: Some(M3eColorPreset::Coral),
            ..k2
        };
        let _ = cache.get_or_update(k3);
        assert_eq!(cache.recompute_count(), 3);
    }

    #[test]
    fn m3e_shell_idle_state_has_no_sidebar_no_audio_telemetry_and_zero_repaint() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            ..Default::default()
        };

        let out = ctx.run(raw_input, |ctx| {
            let frame_out = shell.render_frame(
                ctx,
                &mut classic,
                ClassicFrameInput {
                    state: &state,
                    audio_level: 0.0,
                    account: &mut account,
                    feed_state: &feed_state,
                    liked_ids: &liked_ids,
                    liked_tracks: &[],
                    history: &[],
                    home_feed: &home_feed,
                    np_related_tracks: &[],
                    np_artist_tracks: &[],
                    np_related_loading: false,
                    explore_state: &explore_state,
                    search_state: &search_state,
                    artist_page: None,
                    playlist_page: None,
                    is_searching: false,
                    status_msg: "",
                    error_msg: None,
                    has_dismissable_error: false,
                    ram: Default::default(),
                    gpu_adapter_name: "Test GPU",
                    window_maximized: false,
                    window_fullscreen: false,
                    window_visible: true,
                    window_minimized: false,
                    theme_preset: ThemePreset::M3eTonal,
                    wallpaper_path: None,
                    wallpaper_backdrop: &mut wp_backdrop,
                    artwork: &mut artwork,
                    row_drag: &mut row_drag,
                    volume_wheel: &mut volume_wheel,
                    seek_wheel: &mut seek_wheel,
                    cache_storage: &mut cache_storage,
                    data_dir: &data_dir,
                    downloads: &mut downloads,
                },
            );
            assert!(frame_out.debounce_repaint.is_none());
        });

        assert!(!shell.needs_repaint());
        assert!(!out.shapes.iter().any(|cs| matches!(cs.shape, Shape::Callback(_))));
        let text = collect_rendered_text(&out.shapes);
        assert!(text.contains("Đang phát"));
        assert!(text.contains("Trang chủ"));
        assert!(text.contains("Khám phá"));
        assert!(text.contains("Thư viện"));
        assert!(text.contains("Tìm nhanh..."));
        assert!(text.contains("Sửa & Ghim"));
        assert!(text.contains("M3E Studio"));
        assert!(!text.contains("Audio Telemetry"));
        assert!(!text.contains("Thông số âm thanh"));
    }

    #[test]
    fn top_right_action_island_order_and_grid_helpers_are_exact() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = shell.render_frame(
                    ctx,
                    &mut classic,
                    ClassicFrameInput {
                        state: &state,
                        audio_level: 0.0,
                        account: &mut account,
                        feed_state: &feed_state,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &home_feed,
                        np_related_tracks: &[],
                        np_artist_tracks: &[],
                        np_related_loading: false,
                        explore_state: &explore_state,
                        search_state: &search_state,
                        artist_page: None,
                        playlist_page: None,
                        is_searching: false,
                        status_msg: "",
                        error_msg: None,
                        has_dismissable_error: false,
                        ram: Default::default(),
                        gpu_adapter_name: "Test GPU",
                        window_maximized: false,
                        window_fullscreen: false,
                        window_visible: true,
                        window_minimized: false,
                        theme_preset: ThemePreset::M3eTonal,
                        wallpaper_path: None,
                        wallpaper_backdrop: &mut wp_backdrop,
                        artwork: &mut artwork,
                        row_drag: &mut row_drag,
                        volume_wheel: &mut volume_wheel,
                        seek_wheel: &mut seek_wheel,
                        cache_storage: &mut cache_storage,
                        data_dir: &data_dir,
                        downloads: &mut downloads,
                    },
                );
            },
        );

        fn find_text_x(shape: &Shape, needle: &str) -> Option<f32> {
            match shape {
                Shape::Text(t) if t.galley.job.text == needle => Some(t.pos.x),
                Shape::Vec(v) => v.iter().find_map(|s| find_text_x(s, needle)),
                _ => None,
            }
        }
        let mut edit_x = None;
        let mut studio_x = None;
        for cs in &out.shapes {
            edit_x = edit_x.or_else(|| find_text_x(&cs.shape, "Sửa & Ghim"));
            studio_x = studio_x.or_else(|| find_text_x(&cs.shape, "M3E Studio"));
        }
        let edit_x = edit_x.expect("Edit & Pin rendered");
        let studio_x = studio_x.expect("M3E Studio rendered");
        assert!(
            edit_x < studio_x,
            "Edit & Pin ({edit_x}) must appear left of M3E Studio ({studio_x})"
        );

        // Verify the 4 window control buttons (`Fullscreen`, `Minimize`, `Maximize`, `Close`)
        // in the top bar right island render strictly left-to-right with Close rightmost.
        let mut top_ctrl_xs: Vec<f32> = Vec::new();
        for cs in &out.shapes {
            if let egui::Shape::LineSegment { points, .. } = &cs.shape {
                let y = points[0].y;
                if y < 64.0 && points[0].x > studio_x + 20.0 {
                    top_ctrl_xs.push((points[0].x + points[1].x) * 0.5);
                }
            }
        }
        let min_x = top_ctrl_xs
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let max_x = top_ctrl_xs
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            min_x > studio_x + 40.0 && max_x > min_x + 80.0,
            "Window controls must span left-to-right after M3E Studio (studio_x={studio_x}, min_x={min_x}, max_x={max_x})"
        );

        // Verify exact left-to-right click order: Fullscreen -> Minimize -> Maximize -> Close.
        let close_x = screen.right() - 22.0 - 24.0;
        let max_btn_x = close_x - 34.0;
        let min_btn_x = max_btn_x - 34.0;
        let fs_btn_x = min_btn_x - 34.0;
        assert!(fs_btn_x < min_btn_x && min_btn_x < max_btn_x && max_btn_x < close_x);

        let mut click_at = |x: f32| -> WindowActions {
            let mut acc = WindowActions::default();
            let pos = pos2(x, 38.0);
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        let fout = shell.render_frame(
                            ctx,
                            &mut classic,
                            ClassicFrameInput {
                                state: &state,
                                audio_level: 0.0,
                                account: &mut account,
                                feed_state: &feed_state,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                np_related_tracks: &[],
                                np_artist_tracks: &[],
                                np_related_loading: false,
                                explore_state: &explore_state,
                                search_state: &search_state,
                                artist_page: None,
                                playlist_page: None,
                                is_searching: false,
                                status_msg: "",
                                error_msg: None,
                                has_dismissable_error: false,
                                ram: Default::default(),
                                gpu_adapter_name: "Test GPU",
                                window_maximized: false,
                                window_fullscreen: false,
                                window_visible: true,
                                window_minimized: false,
                                theme_preset: ThemePreset::M3eTonal,
                                wallpaper_path: None,
                                wallpaper_backdrop: &mut wp_backdrop,
                                artwork: &mut artwork,
                                row_drag: &mut row_drag,
                                volume_wheel: &mut volume_wheel,
                                seek_wheel: &mut seek_wheel,
                                cache_storage: &mut cache_storage,
                                data_dir: &data_dir,
                                downloads: &mut downloads,
                            },
                        );
                        acc.toggle_fullscreen |= fout.win_actions.toggle_fullscreen;
                        acc.minimize |= fout.win_actions.minimize;
                        acc.toggle_maximize |= fout.win_actions.toggle_maximize;
                        acc.close |= fout.win_actions.close;
                    },
                );
            }
            acc
        };
        assert!(click_at(fs_btn_x).toggle_fullscreen, "slot 1 must be Fullscreen");
        assert!(click_at(min_btn_x).minimize, "slot 2 must be Minimize");
        assert!(click_at(max_btn_x).toggle_maximize, "slot 3 must be Maximize");
        assert!(click_at(close_x).close, "slot 4 (rightmost) must be Close");

        // Explore 2-column split check across widths.
        for w in [500.0_f32, 900.0, 1280.0, 1920.0] {
            let row = Rect::from_min_size(pos2(20.0, 100.0), vec2(w, 58.0));
            let (l, r) = split_two_column_row(row, 14.0);
            assert!(
                l.right() < r.left(),
                "Explore 2-col rects overlapped at w={w}: l.right={} vs r.left={}",
                l.right(),
                r.left()
            );
        }

        // Home responsive grid calculation check.
        for w in [320.0_f32, 640.0, 960.0, 1280.0, 1800.0] {
            let gap = 14.0;
            let (cols, card_w) = compute_responsive_grid(w, 168.0, gap, 2, 6);
            assert!((2..=6).contains(&cols));
            let total_used = cols as f32 * card_w + (cols - 1) as f32 * gap;
            assert!(total_used <= w + 0.5, "grid overflow at w={w}: {total_used} > {w}");
        }
    }

    #[test]
    fn zen_fullscreen_hides_top_bar_and_settles_idle_when_paused() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            },
            |ctx| {
                let _ = shell.render_frame(
                    ctx,
                    &mut classic,
                    ClassicFrameInput {
                        state: &state,
                        audio_level: 0.0,
                        account: &mut account,
                        feed_state: &feed_state,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &home_feed,
                        np_related_tracks: &[],
                        np_artist_tracks: &[],
                        np_related_loading: false,
                        explore_state: &explore_state,
                        search_state: &search_state,
                        artist_page: None,
                        playlist_page: None,
                        is_searching: false,
                        status_msg: "",
                        error_msg: None,
                        has_dismissable_error: false,
                        ram: Default::default(),
                        gpu_adapter_name: "Test GPU",
                        window_maximized: false,
                        window_fullscreen: true,
                        window_visible: true,
                        window_minimized: false,
                        theme_preset: ThemePreset::M3eTonal,
                        wallpaper_path: None,
                        wallpaper_backdrop: &mut wp_backdrop,
                        artwork: &mut artwork,
                        row_drag: &mut row_drag,
                        volume_wheel: &mut volume_wheel,
                        seek_wheel: &mut seek_wheel,
                        cache_storage: &mut cache_storage,
                        data_dir: &data_dir,
                        downloads: &mut downloads,
                    },
                );
            },
        );
        assert!(!shell.needs_repaint());
        let text = collect_rendered_text(&out.shapes);
        assert!(!text.contains("M3E Studio"));
        assert!(!text.contains("Sửa & Ghim"));
        assert!(text.contains("Chưa phát bài nào"));
    }

    #[test]
    fn mini_dock_open_morph_disc_closes_detail_page_and_returns_to_now_playing() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState {
            destination: M3eDestination::Home,
            ..Default::default()
        };
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();
        let playlist_page = PlaylistPageState {
            playlist: PlaylistSummary {
                id: 99,
                system_urn: None,
                title: "Detail Mix".to_string(),
                creator: "Tester".to_string(),
                artwork_url: None,
                permalink_url: String::new(),
                track_count: 0,
                is_album: false,
            },
            slots: Vec::new(),
            tracks: Vec::new(),
            hydrated_map: HashMap::new(),
            total_expected: 0,
            hydrated_count: 0,
            is_initial_loading: false,
            is_hydrating_more: false,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 1,
        };

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Locate "Mở Đĩa Morph" button rect via rendered text shape position, then click it.
        let mut dock_btn_pos = None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = shell.render_frame(
                    ctx,
                    &mut classic,
                    ClassicFrameInput {
                        state: &state,
                        audio_level: 0.0,
                        account: &mut account,
                        feed_state: &feed_state,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &home_feed,
                        np_related_tracks: &[],
                        np_artist_tracks: &[],
                        np_related_loading: false,
                        explore_state: &explore_state,
                        search_state: &search_state,
                        artist_page: None,
                        playlist_page: Some(&playlist_page),
                        is_searching: false,
                        status_msg: "",
                        error_msg: None,
                        has_dismissable_error: false,
                        ram: Default::default(),
                        gpu_adapter_name: "Test GPU",
                        window_maximized: false,
                        window_fullscreen: false,
                        window_visible: true,
                        window_minimized: false,
                        theme_preset: ThemePreset::M3eTonal,
                        wallpaper_path: None,
                        wallpaper_backdrop: &mut wp_backdrop,
                        artwork: &mut artwork,
                        row_drag: &mut row_drag,
                        volume_wheel: &mut volume_wheel,
                        seek_wheel: &mut seek_wheel,
                        cache_storage: &mut cache_storage,
                        data_dir: &data_dir,
                        downloads: &mut downloads,
                    },
                );
            },
        );
        fn find_text_pos(shape: &Shape, needle: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(t) if t.galley.job.text == needle => Some(t.pos + t.galley.size() * 0.5),
                Shape::Vec(v) => v.iter().find_map(|s| find_text_pos(s, needle)),
                _ => None,
            }
        }
        for cs in &out.shapes {
            if let Some(p) = find_text_pos(&cs.shape, "Mở Đĩa Morph") {
                dock_btn_pos = Some(p);
                break;
            }
        }
        let click_at = dock_btn_pos.expect("mini-dock Mở Đĩa Morph button must render");

        let mut close_pl = false;
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(click_at),
                        egui::Event::PointerButton {
                            pos: click_at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    let fout = shell.render_frame(
                        ctx,
                        &mut classic,
                        ClassicFrameInput {
                            state: &state,
                            audio_level: 0.0,
                            account: &mut account,
                            feed_state: &feed_state,
                            liked_ids: &liked_ids,
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &home_feed,
                            np_related_tracks: &[],
                            np_artist_tracks: &[],
                            np_related_loading: false,
                            explore_state: &explore_state,
                            search_state: &search_state,
                            artist_page: None,
                            playlist_page: Some(&playlist_page),
                            is_searching: false,
                            status_msg: "",
                            error_msg: None,
                            has_dismissable_error: false,
                            ram: Default::default(),
                            gpu_adapter_name: "Test GPU",
                            window_maximized: false,
                            window_fullscreen: false,
                            window_visible: true,
                            window_minimized: false,
                            theme_preset: ThemePreset::M3eTonal,
                            wallpaper_path: None,
                            wallpaper_backdrop: &mut wp_backdrop,
                            artwork: &mut artwork,
                            row_drag: &mut row_drag,
                            volume_wheel: &mut volume_wheel,
                            seek_wheel: &mut seek_wheel,
                            cache_storage: &mut cache_storage,
                            data_dir: &data_dir,
                            downloads: &mut downloads,
                        },
                    );
                    close_pl |= fout.view_actions.close_playlist_page;
                },
            );
        }
        assert!(close_pl, "mini-dock Mở Đĩa Morph must close open playlist detail page");
        assert_eq!(shell.destination, M3eDestination::Bento);
    }

    #[test]
    fn release_wallpaper_buffers_drops_buffers_preserving_seed() {
        let mut shell = M3eShellState::default();
        let wp = LoadedWallpaper {
            rgba: vec![30, 180, 120, 255, 30, 180, 120, 255, 30, 180, 120, 255, 30, 180, 120, 255],
            width: 2,
            height: 2,
            dominant_seed: [30, 180, 120],
        };
        shell
            .wallpaper_state
            .set_loaded(r"C:\Wallpapers\forest.png".to_string(), wp);
        let prev_gen = shell.wallpaper_gen;
        shell.release_wallpaper_buffers();
        assert!(!shell.wallpaper_state.has_buffers());
        assert_eq!(shell.wallpaper_gen, prev_gen.wrapping_add(1));
        assert_eq!(shell.wallpaper_state.dominant_seed(), Some([30, 180, 120]));
    }

    #[test]
    fn resolve_seed_handles_preset_and_monochrome() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.m3e.seed_source = M3eSeedSource::Preset;
        classic.appearance.m3e.color_preset = M3eColorPreset::Rose;
        assert_eq!(
            shell.resolve_seed(&classic, None, None, &artwork),
            M3eColorPreset::Rose.seed_rgb()
        );
    }

    fn sample_track(id: u64, title: &str) -> bong::models::Track {
        bong::models::Track {
            id,
            title: title.to_string(),
            artist: format!("Artist {id}"),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/track-{id}"),
            transcodings: Vec::new(),
        }
    }

    struct TestShellHarness {
        _rt: tokio::runtime::Runtime,
        artwork: ArtworkCache,
        shell: M3eShellState,
        classic: ClassicShell,
        state: AudioState,
        account: AccountUiState,
        feed_state: FeedState,
        liked_ids: HashSet<u64>,
        home_feed: HomeFeedState,
        explore_state: ExploreState,
        search_state: SearchState,
        wp_backdrop: WallpaperBackdrop,
        row_drag: Option<crate::ui::row_drag::RowDrag>,
        volume_wheel: VolumeWheel,
        seek_wheel: SeekWheel,
        cache_storage: cache::Storage,
        data_dir: PathBuf,
        downloads: DownloadsUiState,
    }

    impl TestShellHarness {
        fn new(dest: M3eDestination) -> Self {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio rt");
            let artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let shell = M3eShellState {
                destination: dest,
                ..Default::default()
            };
            let mut classic = ClassicShell::new(None);
            classic.appearance.ui_family = UiFamily::M3eExpressive;
            Self {
                _rt: rt,
                artwork,
                shell,
                classic,
                state: sample_audio_state(),
                account: AccountUiState::default(),
                feed_state: FeedState::default(),
                liked_ids: HashSet::new(),
                home_feed: HomeFeedState::default(),
                explore_state: ExploreState::default(),
                search_state: SearchState::default(),
                wp_backdrop: WallpaperBackdrop::default(),
                row_drag: None,
                volume_wheel: VolumeWheel::default(),
                seek_wheel: SeekWheel::default(),
                cache_storage: cache::Storage::default(),
                data_dir: PathBuf::from("."),
                downloads: DownloadsUiState::default(),
            }
        }

        fn step(
            &mut self,
            ctx: &egui::Context,
            screen: Rect,
            time: f64,
            events: Vec<egui::Event>,
            window_maximized: bool,
        ) -> (egui::FullOutput, ClassicFrameOutput) {
            let mut frame_out = ClassicFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    frame_out = self.shell.render_frame(
                        ctx,
                        &mut self.classic,
                        ClassicFrameInput {
                            state: &self.state,
                            audio_level: 0.0,
                            account: &mut self.account,
                            feed_state: &self.feed_state,
                            liked_ids: &self.liked_ids,
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &self.home_feed,
                            np_related_tracks: &[],
                            np_artist_tracks: &[],
                            np_related_loading: false,
                            explore_state: &self.explore_state,
                            search_state: &self.search_state,
                            artist_page: None,
                            playlist_page: None,
                            is_searching: false,
                            status_msg: "",
                            error_msg: None,
                            has_dismissable_error: false,
                            ram: Default::default(),
                            gpu_adapter_name: "Test GPU",
                            window_maximized,
                            window_fullscreen: false,
                            window_visible: true,
                            window_minimized: false,
                            theme_preset: ThemePreset::M3eTonal,
                            wallpaper_path: None,
                            wallpaper_backdrop: &mut self.wp_backdrop,
                            artwork: &mut self.artwork,
                            row_drag: &mut self.row_drag,
                            volume_wheel: &mut self.volume_wheel,
                            seek_wheel: &mut self.seek_wheel,
                            cache_storage: &mut self.cache_storage,
                            data_dir: &self.data_dir,
                            downloads: &mut self.downloads,
                        },
                    );
                },
            );
            (full, frame_out)
        }

        fn click(
            &mut self,
            ctx: &egui::Context,
            screen: Rect,
            pos: Pos2,
            time_base: f64,
        ) -> WindowActions {
            let mut acc = WindowActions::default();
            for (idx, pressed) in [true, false].into_iter().enumerate() {
                let (_, fout) = self.step(
                    ctx,
                    screen,
                    time_base + idx as f64 * 0.016,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                );
                acc.close |= fout.win_actions.close;
                acc.minimize |= fout.win_actions.minimize;
                acc.toggle_maximize |= fout.win_actions.toggle_maximize;
                acc.toggle_fullscreen |= fout.win_actions.toggle_fullscreen;
            }
            acc
        }
    }

    #[test]
    fn drawers_do_not_overlap_top_chrome_or_mini_dock_and_are_mutually_exclusive() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Open M3E Studio -> Queue must stay closed; drawer bounded between TOP_BAR_H & mini-dock.
        h.shell.toggle_settings();
        assert!(h.shell.is_settings_open() && !h.shell.is_queue_open());
        let mut t = 0.0;
        for _ in 0..80 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }
        let settings_rect = h
            .shell
            .last_settings_drawer_rect()
            .expect("settings drawer rect must be recorded");
        assert!(settings_rect.top() >= TOP_BAR_H - 0.5);
        assert!(settings_rect.bottom() <= screen.bottom() - MINI_DOCK_H + 0.5);

        // Close & Minimize buttons in Top Bar remain 100% clickable while M3E Studio is open.
        let close_pos = pos2(screen.right() - 46.0, 38.0);
        let win_close = h.click(&ctx, screen, close_pos, t + 0.05);
        assert!(win_close.close, "Close must remain clickable over M3E Studio scrim");

        // Opening Queue Drawer closes M3E Studio (mutual exclusivity) and obeys same bounds.
        h.shell.toggle_queue_drawer();
        assert!(h.shell.is_queue_open() && !h.shell.is_settings_open());
        t += 0.1;
        for _ in 0..80 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }
        let queue_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("queue drawer rect must be recorded");
        assert!(queue_rect.top() >= TOP_BAR_H - 0.5);
        assert!(queue_rect.bottom() <= screen.bottom() - MINI_DOCK_H + 0.5);

        let min_pos = pos2(screen.right() - 46.0 - 68.0, 38.0);
        let win_min = h.click(&ctx, screen, min_pos, t + 0.05);
        assert!(win_min.minimize, "Minimize must remain clickable while Queue Drawer is open");
    }

    #[test]
    fn right_action_island_does_not_stretch_when_maximized() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);

        let s_1280 = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        // Warm up 1 frame so `install_m3e_fonts` takes effect before comparing widths.
        let _ = h.step(&ctx, s_1280, 0.016, Vec::new(), false);
        let _ = h.step(&ctx, s_1280, 0.032, Vec::new(), false);
        let w_1280 = h.shell.last_right_island_rect().width();

        let s_1920 = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let _ = h.step(&ctx, s_1920, 0.048, Vec::new(), true);
        let w_1920 = h.shell.last_right_island_rect().width();

        assert!(w_1280 > 180.0 && w_1920 < 480.0, "w_1280={w_1280}, w_1920={w_1920}");
        assert!(
            (w_1920 - w_1280).abs() < 2.0,
            "right island stretched on maximize: 1280={w_1280} vs 1920={w_1920}"
        );
    }

    #[test]
    fn mini_dock_renders_seekbar_and_queue_toggle_within_bounds() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(10, "Dock Track"));
        h.state.position_ms = 45_000;
        h.state.duration_ms = 180_000;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (full, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let dock_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("mini-dock must render on Home tab");
        assert!(dock_rect.height() >= MINI_DOCK_H - 1.0);
        assert!(dock_rect.bottom() <= screen.bottom() + 0.5);

        let text = collect_rendered_text(&full.shapes);
        assert!(text.contains("Mở Đĩa Morph"));
        assert!(text.contains("00:45"));
        assert!(text.contains("03:00"));

        // Hover center of mini-dock seekbar -> SeekWheel activates and seeks +5s.
        let seek_hover_pos = pos2(dock_rect.center().x, dock_rect.bottom() - 26.0);
        let _ = h.step(
            &ctx,
            screen,
            0.032,
            vec![egui::Event::PointerMoved(seek_hover_pos)],
            false,
        );
        assert!(
            h.seek_wheel.is_over(),
            "hovering mini-dock seekbar must arm SeekWheel"
        );
        let mut w_events = vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
        }];
        let mut w_phases = std::collections::VecDeque::from([egui::TouchPhase::Move]);
        assert!(h.seek_wheel.take(
            &mut w_events,
            &mut w_phases,
            1.0,
            Some(seek_hover_pos),
            45.0,
            180.0
        ));
        assert_eq!(h.seek_wheel.target(), Some(50.0));

        // Click Queue toggle button in mini-dock right zone (just left of Focus + Mở Đĩa Morph).
        fn find_morph_rect(shape: &Shape) -> Option<Rect> {
            match shape {
                Shape::Text(t) if t.galley.job.text == "Mở Đĩa Morph" => Some(Rect::from_min_size(
                    pos2(t.pos.x - 13.0, t.pos.y - 8.0),
                    vec2(t.galley.size().x + 26.0, 34.0),
                )),
                Shape::Vec(v) => v.iter().find_map(find_morph_rect),
                _ => None,
            }
        }
        let morph_rect = full
            .shapes
            .iter()
            .find_map(|cs| find_morph_rect(&cs.shape))
            .expect("Mở Đĩa Morph pill rect");
        let queue_btn_pos = pos2(morph_rect.left() - 6.0 - 34.0 - 6.0 - 17.0, dock_rect.center().y);
        assert!(dock_rect.contains(queue_btn_pos));
        let _ = h.click(&ctx, screen, queue_btn_pos, 0.08);
        assert!(
            h.shell.is_queue_open(),
            "clicking mini-dock Queue toggle must open Global Queue Drawer"
        );
    }

    #[test]
    fn focus_view_toggle_preserves_tab_and_renders_up_next_autoplay_and_chrome() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        let t1 = sample_track(1, "Focus Song");
        let t2 = sample_track(2, "Next Song");
        h.state.active_track = Some(t1.clone());
        h.state.queue = vec![t1, t2].into();
        h.state.queue_index = Some(0);

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_focus();
        assert!(h.shell.is_focus_open());
        let (full, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let text = collect_rendered_text(&full.shapes);
        assert!(text.contains("Focus Song"));
        assert!(text.contains("Next Song"));
        assert!(text.contains("Tự động phát bài tương tự"));

        // Window chrome remains clickable in Focus View.
        let win_close = h.click(&ctx, screen, pos2(screen.right() - 46.0, 38.0), 0.05);
        assert!(win_close.close, "Focus View Close chrome must remain clickable");

        // Esc closes Focus View and preserves active tab without resetting maximize.
        let (_, esc_out) = h.step(
            &ctx,
            screen,
            0.12,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(!h.shell.is_focus_open());
        assert_eq!(h.shell.destination(), M3eDestination::Explore);
        assert!(!esc_out.win_actions.toggle_maximize);
    }

    #[test]
    fn home_shelves_render_single_row_horizontal_carousels() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.home_feed.quick_picks = (0..12)
            .map(|i| sample_track(100 + i, &format!("QuickTrack {i}")))
            .collect();
        h.home_feed.mixed_selections = vec![bong::models::MixedSelection {
            id: "mix_0".to_string(),
            title: "Mixed Vibes".to_string(),
            description: None,
            playlists: (0..12)
                .map(|i| PlaylistSummary {
                    id: 200 + i,
                    system_urn: None,
                    title: format!("Mix {i}"),
                    creator: "DJ".to_string(),
                    artwork_url: None,
                    permalink_url: String::new(),
                    track_count: 10,
                    is_album: false,
                })
                .collect(),
        }];

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (full, _) = h.step(&ctx, screen, 2.0, Vec::new(), false);

        assert!(
            crate::ui::classic::shelf::shelf_is_overflowing(&ctx, "m3e_home_quick_picks"),
            "Quick Picks shelf must overflow horizontally in single-row SmoothShelf"
        );

        let mut title_ys = Vec::new();
        fn collect_title_ys(shape: &Shape, ys: &mut Vec<f32>) {
            match shape {
                Shape::Text(t) if t.galley.job.text.starts_with("QuickTrack ") => {
                    ys.push(t.pos.y);
                }
                Shape::Vec(v) => {
                    for s in v {
                        collect_title_ys(s, ys);
                    }
                }
                _ => {}
            }
        }
        for cs in &full.shapes {
            collect_title_ys(&cs.shape, &mut title_ys);
        }
        assert!(title_ys.len() >= 4, "expected visible horizontal cards, got {}", title_ys.len());
        let min_y = title_ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = title_ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (max_y - min_y).abs() < 2.0,
            "Home Quick Picks wrapped to multiple rows: min_y={min_y}, max_y={max_y}"
        );
    }
}
