//! Material 3 Expressive (M3E) desktop shell (Wave UI-1c).
//!
//! Pure tonal elevation, 100% static background (static wallpaper + scrim or static organic blobs),
//! zero Kawarp, zero Dual Kawase blur, off-UI-thread wallpaper decoding, memoized OKLCH palette cache,
//! collapsible Wide Navigation Rail, editable 12-column Bento canvas, and zero-idle repaint gating.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use bong::config::{AppLanguage, M3eColorPreset, UiFamily};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, LayerId, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextEdit, UiBuilder, Vec2, epaint::Shadow, pos2, vec2,
};

use crate::ui::classic::pages::{
    artist::render_artist_view_with_drag, explore::render_explore_view_with_drag,
    feed::render_feed_view_with_drag, home::render_home_view_with_drag,
    library::render_library_view_with_drag, playlist::render_playlist_view_with_drag,
    search::render_search_view_with_drag, settings::render_settings_view_with_downloads,
};
use crate::ui::classic::preset::{ClassicPreset, PresetId, ThemeMode};
use crate::ui::classic::theme::{BongTheme, ThemePreset};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts::{UiFontFamily, bold, install_fonts, medium, regular};
use crate::ui::i18n::{self, M3eTextKey};
use crate::ui::m3e::bento::{
    BentoRenderInput, BentoState, render_bento_canvas, reset_layout_to_preset,
};
use crate::ui::m3e::color::{
    self, DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, M3ePalette, M3eSeedSource, generate_palette,
    parse_hex_rgb,
};
use crate::ui::m3e::controls::{self, TransportGroupState};
use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D, SpringSpec};
use crate::ui::m3e::settings::{
    M3eSettingsDrawerState, M3eSettingsInput, pick_wallpaper_file_native,
    render_m3e_settings_drawer,
};
use crate::ui::m3e::shapes::{self, M3eShapeKind};
use crate::ui::m3e::wallpaper::{
    self, DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, WallpaperError, WallpaperState,
};
use crate::ui::state::{NavDestination, PlayerBarActions, ViewsActions, WindowActions};
use crate::ui::window_frame::{handle_drag_response, handle_edge_resize_hit_targets};

const RAIL_COMPACT_W: f32 = 88.0;
const RAIL_EXPANDED_W: f32 = 220.0;
const TOP_BAR_H: f32 = 56.0;
const MINI_BAR_H: f32 = 74.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum M3eDestination {
    #[default]
    Bento,
    Home,
    Explore,
    Feed,
    Search,
    Library,
    Settings,
}

impl M3eDestination {
    const RAIL_ITEMS: [Self; 7] = [
        Self::Bento,
        Self::Home,
        Self::Explore,
        Self::Feed,
        Self::Search,
        Self::Library,
        Self::Settings,
    ];

    fn icon_key(self) -> IconKey {
        match self {
            Self::Bento => IconKey::MusicNote,
            Self::Home => IconKey::Home,
            Self::Explore => IconKey::Explore,
            Self::Feed => IconKey::Feed,
            Self::Search => IconKey::Search,
            Self::Library => IconKey::Library,
            Self::Settings => IconKey::Gear,
        }
    }

    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Bento => "Bento",
            Self::Home => i18n::nav_label(lang, NavDestination::Home),
            Self::Explore => i18n::nav_label(lang, NavDestination::Explore),
            Self::Feed => i18n::nav_label(lang, NavDestination::Feed),
            Self::Search => i18n::nav_label(lang, NavDestination::Search),
            Self::Library => i18n::nav_label(lang, NavDestination::Library),
            Self::Settings => i18n::nav_label(lang, NavDestination::Settings),
        }
    }

    fn to_nav(self) -> Option<NavDestination> {
        match self {
            Self::Bento => None,
            Self::Home => Some(NavDestination::Home),
            Self::Explore => Some(NavDestination::Explore),
            Self::Feed => Some(NavDestination::Feed),
            Self::Search => Some(NavDestination::Search),
            Self::Library => Some(NavDestination::Library),
            Self::Settings => Some(NavDestination::Settings),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteCacheKey {
    pub seed: [u8; 3],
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
            palette: generate_palette(
                DEFAULT_M3E_SEED,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                true,
            ),
            recompute_count: 0,
        }
    }

    pub fn get_or_update(&mut self, key: PaletteCacheKey) -> &M3ePalette {
        if self.key != Some(key) {
            self.palette = generate_palette(key.seed, key.scheme, key.contrast, key.is_dark);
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
    rail_expanded: bool,
    rail_width_spring: Spring1D,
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
    mini_art_rotation_rad: f32,
    arrive_armed: bool,
    last_dest: M3eDestination,
    last_bento_preset: String,
    last_detail_open: (bool, bool),
    playing_motion_active: bool,
    last_frame_at: Instant,
}

impl Default for M3eShellState {
    fn default() -> Self {
        let (wp_tx, wp_rx) = mpsc::channel();
        Self {
            destination: M3eDestination::Bento,
            rail_expanded: false,
            rail_width_spring: Spring1D::new(RAIL_COMPACT_W, FAST_SPATIAL),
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
            mini_art_rotation_rad: 0.0,
            arrive_armed: false,
            last_dest: M3eDestination::Bento,
            last_bento_preset: String::new(),
            last_detail_open: (false, false),
            playing_motion_active: false,
            last_frame_at: Instant::now(),
        }
    }
}

impl M3eShellState {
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

    fn sync_arrive_transition(
        &mut self,
        ctx: &egui::Context,
        bento_preset: &str,
        detail_open: (bool, bool),
    ) {
        if self.last_bento_preset.is_empty() {
            self.last_bento_preset = bento_preset.to_string();
        }
        let dest_changed = self.destination != self.last_dest;
        let preset_changed = bento_preset != self.last_bento_preset;
        let detail_changed = detail_open != self.last_detail_open;
        if dest_changed || preset_changed || detail_changed {
            let ui_time = ctx.input(|i| i.time);
            crate::ui::arrive::page(ctx, ui_time);
            self.arrive_armed = true;
            self.last_dest = self.destination;
            self.last_bento_preset = bento_preset.to_string();
            self.last_detail_open = detail_open;
        }
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        let s = self.palette_cache.current().surface;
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
        vector::set_active_preset(ctx, PresetId::BetterYtm);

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

        // Release wallpaper buffers if disabled, path changed, or window minimized/hidden.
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

        // 2) Resolve active track artwork, memoized seed & M3E dynamic palette.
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

        let seed = self.resolve_seed(classic, display_track, cover_url, input.artwork);
        let effective_scheme = if classic.appearance.m3e.seed_source == M3eSeedSource::Preset
            && classic.appearance.m3e.color_preset == M3eColorPreset::Monochrome
        {
            M3eColorScheme::Monochrome
        } else {
            classic.appearance.m3e.color_scheme
        };
        let cache_key = PaletteCacheKey {
            seed,
            scheme: effective_scheme,
            contrast: classic.appearance.m3e.contrast,
            is_dark,
        };
        let palette = *self.palette_cache.get_or_update(cache_key);

        install_fonts(ctx, UiFontFamily::Inter, false);
        let target_zoom = classic.appearance.ui_zoom.clamp(0.8, 1.5);
        if (target_zoom - self.last_applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(target_zoom);
            self.last_applied_zoom = target_zoom;
        }
        if self.last_applied_key != Some(cache_key) {
            apply_m3e_style(ctx, &palette, is_dark);
            self.last_applied_key = Some(cache_key);
        }

        // 3) 100% static background on LayerId::background() (0 Kawarp, 0 Dual Kawase blur).
        let screen_rect = ctx.screen_rect();
        let bg_painter = ctx.layer_painter(LayerId::background());
        bg_painter.rect_filled(screen_rect, CornerRadius::ZERO, palette.surface);
        if classic.appearance.m3e.wallpaper_enabled && input.window_visible && !input.window_minimized
        {
            if let Some(tex) = self.wallpaper_state.ensure_texture(ctx) {
                let uv = aspect_fill_uv(screen_rect.size(), tex.size_vec2());
                bg_painter.image(tex.id(), screen_rect, uv, Color32::WHITE);
                bg_painter.rect_filled(
                    screen_rect,
                    CornerRadius::ZERO,
                    unorm_black(classic.appearance.m3e.wallpaper_scrim),
                );
            } else {
                shapes::paint_static_organic_blobs(&bg_painter, screen_rect, &palette);
            }
        } else {
            shapes::paint_static_organic_blobs(&bg_painter, screen_rect, &palette);
        }

        let mut out = ClassicFrameOutput::default();
        let lang = classic.appearance.language;

        // 4) Collapsible Wide Navigation Rail (88 px <-> 220 px via FAST_SPATIAL spring).
        let target_rail_w = if self.rail_expanded {
            RAIL_EXPANDED_W
        } else {
            RAIL_COMPACT_W
        };
        self.rail_width_spring.set_target(target_rail_w);
        let rail_moving = self.rail_width_spring.step(dt);
        let rail_w = self.rail_width_spring.value.clamp(RAIL_COMPACT_W, RAIL_EXPANDED_W);

        egui::SidePanel::left("m3e_nav_rail")
            .resizable(false)
            .show_separator_line(false)
            .exact_width(rail_w)
            .frame(
                Frame::new()
                    .fill(palette.surface_container_low)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(12, 24)),
            )
            .show(ctx, |ui| {
                self.render_nav_rail(ui, &palette, lang, classic, &input, &mut out);
            });

        let show_bento = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();
        let initial_loading = !show_bento && is_m3e_page_initial_loading(self.destination, &input);
        let bg_loading = !show_bento
            && !initial_loading
            && is_m3e_background_loading(self.destination, &input);

        // 5) Draggable Top Header Bar + Custom Window Controls.
        egui::TopBottomPanel::top("m3e_top_bar")
            .exact_height(TOP_BAR_H)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ctx, |ui| {
                self.render_top_header(
                    ui,
                    &palette,
                    lang,
                    classic,
                    &input,
                    show_bento,
                    bg_loading,
                    &mut out,
                );
            });

        // 6) Compact Tonal Bottom Mini-Playback Bar when browsing outside Bento.
        let mut mini_play_repaint = false;
        if !show_bento {
            egui::TopBottomPanel::bottom("m3e_mini_player_bar")
                .exact_height(MINI_BAR_H)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::symmetric(16, 6)),
                )
                .show(ctx, |ui| {
                    mini_play_repaint = self.render_bottom_mini_bar(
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
        }

        let detail_open = (input.playlist_page.is_some(), input.artist_page.is_some());
        self.sync_arrive_transition(ctx, &classic.appearance.m3e.bento_preset, detail_open);
        let show_bento = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();

        // 7) Main Content Area: Bento Canvas OR Existing Browse / Detail Pages.
        let mut bento_needs_repaint = false;
        let mut bento_playing_motion = false;
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                if show_bento {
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
                        if classic.nav != NavDestination::Settings {
                            classic.cache_status = None;
                        }
                    }
                    let reset_scroll = std::mem::take(&mut classic.pending_scroll_reset);
                    let m3e_theme = bong_theme_from_m3e_palette(
                        &palette,
                        lang,
                        is_dark,
                        classic.appearance.anim_speed,
                    );
                    let (page_actions, page_changed) = Frame::new()
                        .outer_margin(Margin::same(20))
                        .fill(palette.surface_container_low)
                        .corner_radius(CornerRadius::same(24))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::ZERO)
                        .show(ui, |ui| {
                            if initial_loading {
                                render_m3e_loading_skeleton(ui, &palette);
                                (ViewsActions::default(), false)
                            } else {
                                render_browse_page(
                                    ui,
                                    &m3e_theme,
                                    classic,
                                    &mut input,
                                    self.destination,
                                    reset_scroll,
                                )
                            }
                        })
                        .inner;
                    config_changed |= page_changed;
                    let prev_views = std::mem::take(&mut out.view_actions);
                    out.view_actions = merge_views_actions(prev_views, page_actions);
                }
            });

        // Sync view navigation triggers emitted by Bento / browse pages.
        if out.view_actions.go_search {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }
        if out.submit_search_query.is_some() {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }

        // 8) M3E Settings Side Sheet / Drawer.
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
            },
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
        if let Some(preset_id) = settings_out.apply_bento_preset {
            reset_layout_to_preset(&mut classic.appearance.m3e, preset_id);
            config_changed = true;
        }
        if settings_out.reset_bento_layout {
            let active_preset = classic.appearance.m3e.bento_preset.clone();
            reset_layout_to_preset(&mut classic.appearance.m3e, &active_preset);
            config_changed = true;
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

        let switched_to_classic = settings_out.switch_to_classic
            || classic.appearance.ui_family == UiFamily::Classic;
        if settings_out.switch_to_classic {
            classic.appearance.ui_family = UiFamily::Classic;
        }
        if switched_to_classic {
            self.release_wallpaper_buffers();
            self.settings_open = false;
            classic.sync_appearance(ctx, None, input.theme_preset, true);
        } else if config_changed || out.view_actions.save_dsp_config {
            classic.save_config();
        }

        // 9) Edge Resize Hit Targets + Zero-Idle Repaint Gating + 30 FPS Playing Cadence.
        self.sync_arrive_transition(ctx, &classic.appearance.m3e.bento_preset, detail_open);
        handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);

        self.playing_motion_active = (if show_bento {
            bento_playing_motion || input.state.is_playing
        } else {
            input.state.is_playing
        }) && input.window_visible
            && !input.window_minimized;

        classic.arrive_active = crate::ui::arrive::is_active(ctx);
        classic.shelf_scroll_active = crate::ui::classic::shelf::is_active(ctx);
        classic.row_drag_active = crate::ui::row_drag::is_dragging(input.row_drag);

        self.last_needs_repaint = rail_moving
            || bento_needs_repaint
            || mini_play_repaint
            || settings_out.needs_repaint
            || input.state.is_buffering
            || classic.arrive_active;
        if self.last_needs_repaint {
            ctx.request_repaint();
        } else if initial_loading || bg_loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        out
    }

    fn resolve_seed(
        &mut self,
        classic: &ClassicShell,
        display_track: Option<&bong::models::Track>,
        cover_url: Option<&str>,
        artwork: &crate::ui::artwork::ArtworkCache,
    ) -> [u8; 3] {
        match classic.appearance.m3e.seed_source {
            M3eSeedSource::AlbumArt => {
                let (Some(track), Some(url)) = (display_track, cover_url) else {
                    return DEFAULT_M3E_SEED;
                };
                if let Some((cached_id, ref cached_url, cached_seed)) = self.album_seed_cache {
                    if cached_id == track.id && cached_url == url {
                        return cached_seed;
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
                        return seed;
                    }
                }
                artwork
                    .accent_color(url)
                    .map(|c| [c.r(), c.g(), c.b()])
                    .unwrap_or(DEFAULT_M3E_SEED)
            }
            M3eSeedSource::Preset => classic.appearance.m3e.color_preset.seed_rgb(),
            M3eSeedSource::Wallpaper => self
                .wallpaper_state
                .dominant_seed()
                .or(classic.appearance.m3e.cached_wallpaper_seed)
                .unwrap_or(DEFAULT_M3E_SEED),
            M3eSeedSource::Custom => {
                parse_hex_rgb(&classic.appearance.m3e.custom_seed_hex).unwrap_or(DEFAULT_M3E_SEED)
            }
        }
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

    fn render_nav_rail(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        out: &mut ClassicFrameOutput,
    ) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let avail_w = ui.available_width().max(40.0);
        let show_labels = avail_w >= 136.0;

        // Top hamburger expand/collapse toggle.
        let toggle_tip = i18n::m3e_text(
            lang,
            if self.rail_expanded {
                M3eTextKey::CollapseNav
            } else {
                M3eTextKey::ExpandNav
            },
        );
        let toggle_size = vec2(if show_labels { avail_w } else { 56.0 }, 42.0);
        let (toggle_rect, toggle_resp) = ui.allocate_exact_size(toggle_size, Sense::click());
        let toggle_resp = toggle_resp
            .on_hover_text(toggle_tip)
            .on_hover_cursor(CursorIcon::PointingHand);
        if toggle_resp.hovered() || toggle_resp.is_pointer_button_down_on() {
            let alpha = if toggle_resp.is_pointer_button_down_on() {
                0.12
            } else {
                0.08
            };
            ui.painter().rect_filled(
                toggle_rect,
                CornerRadius::same(21),
                unorm_tint(palette.on_surface, alpha),
            );
        }
        let icon_cx = if show_labels {
            toggle_rect.left() + 26.0
        } else {
            toggle_rect.center().x
        };
        vector::paint_icon(
            ui.painter(),
            IconKey::Hamburger,
            pos2(icon_cx, toggle_rect.center().y),
            20.0,
            palette.on_surface_variant,
        );
        if show_labels {
            ui.painter().text(
                pos2(icon_cx + 22.0, toggle_rect.center().y),
                egui::Align2::LEFT_CENTER,
                "Bông",
                font_bold(ui.ctx(), 15.0),
                palette.on_surface,
            );
        }
        if toggle_resp.clicked() {
            self.rail_expanded = !self.rail_expanded;
            ui.ctx().request_repaint();
        }

        ui.add_space(6.0);

        for dest in M3eDestination::RAIL_ITEMS {
            let active = self.destination == dest
                && input.playlist_page.is_none()
                && input.artist_page.is_none();
            let row_h = if show_labels { 42.0 } else { 54.0 };
            let (row_rect, row_resp) =
                ui.allocate_exact_size(vec2(avail_w, row_h), Sense::click());
            let row_resp = row_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(dest.label(lang));

            let pill_rect = if show_labels {
                row_rect
            } else {
                Rect::from_center_size(
                    pos2(row_rect.center().x, row_rect.top() + 18.0),
                    vec2(56.0, 32.0),
                )
            };

            if active {
                controls::paint_nav_active_shape(
                    ui.painter(),
                    pill_rect,
                    M3eShapeKind::Pill,
                    palette,
                );
            } else if row_resp.hovered() || row_resp.is_pointer_button_down_on() {
                let alpha = if row_resp.is_pointer_button_down_on() {
                    0.12
                } else {
                    0.08
                };
                ui.painter().rect_filled(
                    pill_rect,
                    CornerRadius::same(16),
                    unorm_tint(palette.on_surface, alpha),
                );
            }

            let fg = if active {
                palette.on_secondary_container
            } else {
                palette.on_surface_variant
            };

            if show_labels {
                let ic = pos2(pill_rect.left() + 24.0, pill_rect.center().y);
                vector::paint_icon(ui.painter(), dest.icon_key(), ic, 19.0, fg);
                ui.painter().text(
                    pos2(ic.x + 22.0, pill_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    dest.label(lang),
                    if active {
                        font_bold(ui.ctx(), 13.5)
                    } else {
                        font_medium(ui.ctx(), 13.5)
                    },
                    fg,
                );
            } else {
                vector::paint_icon(ui.painter(), dest.icon_key(), pill_rect.center(), 19.0, fg);
                ui.painter().text(
                    pos2(row_rect.center().x, pill_rect.bottom() + 10.0),
                    egui::Align2::CENTER_CENTER,
                    dest.label(lang),
                    if active {
                        font_bold(ui.ctx(), 11.0)
                    } else {
                        font_medium(ui.ctx(), 11.0)
                    },
                    if active {
                        palette.on_surface
                    } else {
                        palette.on_surface_variant
                    },
                );
            }

            if row_resp.clicked() {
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
                ui.ctx().request_repaint();
            }
        }

        // Bottom M3E Studio drawer toggle anchored to bottom of rail.
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            let studio_label = i18n::m3e_text(lang, M3eTextKey::M3eSettings);
            let btn_size = vec2(if show_labels { avail_w } else { 56.0 }, 40.0);
            let (btn_rect, btn_resp) = ui.allocate_exact_size(btn_size, Sense::click());
            let btn_resp = btn_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(studio_label);
            let bg = if self.settings_open {
                palette.primary_container
            } else if btn_resp.hovered() {
                palette.surface_container_highest
            } else {
                palette.surface_container_high
            };
            let fg = if self.settings_open {
                palette.on_primary_container
            } else {
                palette.on_surface
            };
            ui.painter()
                .rect_filled(btn_rect, CornerRadius::same(20), bg);
            if show_labels {
                let ic = pos2(btn_rect.left() + 22.0, btn_rect.center().y);
                vector::paint_icon(ui.painter(), IconKey::Gear, ic, 17.0, fg);
                ui.painter().text(
                    pos2(ic.x + 20.0, btn_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    studio_label,
                    font_medium(ui.ctx(), 12.5),
                    fg,
                );
            } else {
                vector::paint_icon(ui.painter(), IconKey::Gear, btn_rect.center(), 18.0, fg);
            }
            if btn_resp.clicked() {
                self.settings_open = !self.settings_open;
                ui.ctx().request_repaint();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_top_header(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        show_bento: bool,
        bg_loading: bool,
        out: &mut ClassicFrameOutput,
    ) {
        let header_rect = ui.max_rect();
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;

            let title = if let Some(pl) = input.playlist_page {
                pl.playlist.title.as_str()
            } else if let Some(art) = input.artist_page {
                art.artist.username.as_str()
            } else if self.destination == M3eDestination::Bento {
                i18n::m3e_text(lang, M3eTextKey::BentoStudio)
            } else {
                self.destination.label(lang)
            };

            let search_visible = self.destination == M3eDestination::Search
                && input.playlist_page.is_none()
                && input.artist_page.is_none();
            let title_max_w = (header_rect.width() * if search_visible { 0.24 } else { 0.48 }).max(80.0);
            ui.allocate_ui_with_layout(
                vec2(title_max_w, 34.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_max_width(title_max_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(font_bold(ui.ctx(), 22.0))
                                .color(palette.on_surface),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );

            // Inline tonal Search box when Search destination is active.
            if search_visible {
                let search_w = (header_rect.width() * 0.34).clamp(180.0, 380.0);
                Frame::new()
                    .fill(palette.surface_container_high)
                    .corner_radius(CornerRadius::same(18))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(12, 4))
                    .show(ui, |ui| {
                        ui.set_min_height(26.0);
                        ui.horizontal(|ui| {
                            let hint = i18n::tr(
                                lang,
                                "Tìm bài hát, nghệ sĩ, playlist...",
                                "Search tracks, artists, playlists...",
                            );
                            let edit = TextEdit::singleline(&mut classic.search_bar.query_input)
                                .hint_text(hint)
                                .frame(false)
                                .desired_width((search_w - 44.0).max(110.0));
                            let resp = ui.add(edit);
                            if classic.search_bar.focus_requested {
                                resp.request_focus();
                                classic.search_bar.focus_requested = false;
                            }
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let (btn_rect, btn_resp) =
                                ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                            let btn_resp = btn_resp.on_hover_cursor(CursorIcon::PointingHand);
                            vector::paint_icon(
                                ui.painter(),
                                IconKey::Search,
                                btn_rect.center(),
                                15.0,
                                palette.on_surface_variant,
                            );
                            if btn_resp.clicked() || ((resp.lost_focus() || resp.has_focus()) && enter) {
                                let trimmed = classic.search_bar.query_input.trim().to_string();
                                if !trimmed.is_empty() {
                                    out.submit_search_query = Some(trimmed);
                                }
                            }
                        });
                    });
            }

            // Right-side controls + custom `- [] x` buttons, leaving middle empty space draggable.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Custom window controls: Close, Maximize/Restore, Minimize (right-to-left order).
                render_window_ctrl_button(
                    ui,
                    palette,
                    WindowCtrlKind::Close,
                    input.window_maximized,
                    &mut out.win_actions,
                );
                render_window_ctrl_button(
                    ui,
                    palette,
                    WindowCtrlKind::Maximize,
                    input.window_maximized,
                    &mut out.win_actions,
                );
                render_window_ctrl_button(
                    ui,
                    palette,
                    WindowCtrlKind::Minimize,
                    input.window_maximized,
                    &mut out.win_actions,
                );

                ui.add_space(4.0);

                // M3E Studio drawer button.
                let studio_text = i18n::m3e_text(lang, M3eTextKey::M3eSettings);
                let (st_bg, st_fg) = if self.settings_open {
                    (palette.secondary_container, palette.on_secondary_container)
                } else {
                    (palette.surface_container_high, palette.on_surface)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(studio_text)
                                .font(font_medium(ui.ctx(), 12.5))
                                .color(st_fg),
                        )
                            .fill(st_bg)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(0.0, 32.0))
                            .corner_radius(CornerRadius::same(16)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.settings_open = !self.settings_open;
                    ui.ctx().request_repaint();
                }

                // Edit Layout pill when Bento is active.
                if show_bento {
                    let edit_text = i18n::m3e_text(
                        lang,
                        if self.bento_state.edit_mode {
                            M3eTextKey::Done
                        } else {
                            M3eTextKey::EditLayout
                        },
                    );
                    let (ed_bg, ed_fg) = if self.bento_state.edit_mode {
                        (palette.primary_container, palette.on_primary_container)
                    } else {
                        (palette.surface_container_high, palette.on_surface)
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(edit_text)
                                    .font(font_medium(ui.ctx(), 12.5))
                                    .color(ed_fg),
                            )
                            .fill(ed_bg)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(0.0, 32.0))
                            .corner_radius(CornerRadius::same(16)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.bento_state.edit_mode = !self.bento_state.edit_mode;
                        ui.ctx().request_repaint();
                    }
                } else if self.destination != M3eDestination::Settings {
                    let (rl_rect, rl_resp) =
                        ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                    let rl_resp = rl_resp
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(i18n::tr(lang, "Tải lại", "Reload"));
                    let rl_bg = if rl_resp.hovered() {
                        palette.surface_container_highest
                    } else {
                        palette.surface_container_high
                    };
                    ui.painter()
                        .rect_filled(rl_rect, CornerRadius::same(16), rl_bg);
                    vector::paint_icon(
                        ui.painter(),
                        IconKey::Reload,
                        rl_rect.center(),
                        15.0,
                        palette.on_surface_variant,
                    );
                    if rl_resp.clicked() {
                        out.view_actions.reload_page = true;
                    }
                }

                if bg_loading {
                    let (loader_r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                    controls::m3e_buffer_loader(
                        ui.painter(),
                        loader_r.center(),
                        26.0,
                        true,
                        ui.input(|i| i.time),
                        palette,
                    );
                }

                // Remaining open space in the header acts as the drag/double-click bar.
                let avail = ui.available_rect_before_wrap();
                if avail.width() > 8.0 {
                    let (_, drag_resp) = ui.allocate_exact_size(
                        vec2(avail.width(), header_rect.height().max(32.0)),
                        Sense::click_and_drag(),
                    );
                    handle_drag_response(&drag_resp, &mut out.win_actions);
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn render_bottom_mini_bar(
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
            .or(input.state.loading_track.as_ref());

        self.mini_art_morph_spring
            .set_spec(SpringSpec::from_preset(classic.appearance.m3e.motion_preset));
        self.mini_art_morph_spring
            .set_target(if input.state.is_playing { 1.0 } else { 0.0 });
        needs_repaint |= self.mini_art_morph_spring.step(dt);
        if input.state.is_playing && input.window_visible && !input.window_minimized {
            self.mini_art_rotation_rad = (self.mini_art_rotation_rad
                + dt * 7.0_f32.to_radians())
            .rem_euclid(std::f32::consts::TAU);
        } else if self.mini_art_morph_spring.is_settled() {
            self.mini_art_rotation_rad = 0.0;
        }

        Frame::new()
            .fill(palette.surface_container_high)
            .corner_radius(CornerRadius::same(24))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    // 44 px morphed & gently rotating cover thumbnail
                    let thumb_rect = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                    let tex_id = track
                        .and_then(|t| t.artwork_url.as_deref())
                        .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                    let target_shape = M3eShapeKind::from_id(&classic.appearance.m3e.album_shape);
                    let morphed = shapes::morph_shapes(
                        M3eShapeKind::Circle.polygon(),
                        target_shape.polygon(),
                        self.mini_art_morph_spring.value,
                    );
                    let rotated = shapes::rotate_polygon(&morphed, self.mini_art_rotation_rad);
                    shapes::paint_morphed_artwork(
                        ui.painter(),
                        thumb_rect.0,
                        &rotated,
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
                    }

                    // Track title & artist (bounded width so right controls never clip)
                    let total_w = ui.available_width();
                    let right_reserve = 350.0_f32.min(total_w * 0.62);
                    let text_w = (total_w - right_reserve - 16.0).max(60.0);
                    ui.allocate_ui_with_layout(
                        vec2(text_w, 42.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(text_w);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let title_text = track
                                .map(|t| t.title.as_str())
                                .unwrap_or_else(|| {
                                    i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying)
                                });
                            let artist_text = track.map(|t| t.artist.as_str()).unwrap_or("");
                            ui.add(
                                egui::Label::new(
                                    RichText::new(title_text)
                                        .font(font_medium(ui.ctx(), 13.0))
                                        .color(palette.on_surface),
                                )
                                .truncate()
                                .selectable(false),
                            );
                            if !artist_text.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(artist_text)
                                            .font(regular(11.5))
                                            .color(palette.on_surface_variant),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        // Quick jump back to Bento studio
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Bento")
                                        .font(font_medium(ui.ctx(), 12.0))
                                        .color(palette.on_secondary_container),
                                )
                                .fill(palette.secondary_container)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(0.0, 34.0))
                                .corner_radius(CornerRadius::same(17)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.destination = M3eDestination::Bento;
                            if input.playlist_page.is_some() {
                                view_actions.close_playlist_page = true;
                            }
                            if input.artist_page.is_some() {
                                view_actions.close_artist_page = true;
                            }
                        }

                        // Monospace MM:SS / MM:SS position/duration pill before Bento button
                        let pos_ms = input
                            .state
                            .position_ms
                            .min(input.state.duration_ms.max(input.state.position_ms));
                        let time_label = format!(
                            "{} / {}",
                            crate::ui::state::format_duration_ms(pos_ms),
                            crate::ui::state::format_duration_ms(input.state.duration_ms),
                        );
                        Frame::new()
                            .fill(palette.surface_container)
                            .corner_radius(CornerRadius::same(14))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(time_label)
                                        .font(egui::FontId::new(11.5, egui::FontFamily::Monospace))
                                        .color(palette.on_surface_variant),
                                );
                            });

                        // Connected M3E transport button group [Prev | Play/Pause | Next]
                        let transport_out = controls::m3e_transport_button_group(
                            ui,
                            input.state.is_playing,
                            38.0,
                            palette,
                            classic.appearance.m3e.motion_preset,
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
                });
            });

        needs_repaint
    }
}

fn is_m3e_page_initial_loading(dest: M3eDestination, input: &ClassicFrameInput<'_>) -> bool {
    if let Some(p) = input.playlist_page {
        (p.is_initial_loading || p.is_hydrating_more) && p.tracks.is_empty()
    } else if let Some(p) = input.artist_page {
        (p.is_profile_loading || p.top_tracks.loading) && p.top_tracks.items.is_empty()
    } else {
        match dest {
            M3eDestination::Bento | M3eDestination::Settings => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && input.home_feed.quick_picks.is_empty()
                    && input.home_feed.mixed_selections.is_empty()
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_current()
                    && input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Feed => input.feed_state.loading && input.feed_state.items.is_empty(),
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
            M3eDestination::Bento | M3eDestination::Settings => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && (!input.home_feed.quick_picks.is_empty()
                        || !input.home_feed.mixed_selections.is_empty())
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_any()
                    && !input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Feed => {
                input.feed_state.is_loading_any() && !input.feed_state.items.is_empty()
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

fn render_m3e_loading_skeleton(ui: &mut egui::Ui, palette: &M3ePalette) {
    let card_rect = ui.available_rect_before_wrap();
    Frame::NONE.inner_margin(Margin::same(24)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let w = ui.available_width().max(240.0);

        // Header bar placeholder
        let (hdr_rect, _) =
            ui.allocate_exact_size(vec2((w * 0.42).clamp(160.0, 320.0), 28.0), Sense::hover());
        controls::m3e_skeleton_rect(ui, hdr_rect, CornerRadius::same(14), true, palette);
        ui.add_space(18.0);

        // 3 square cards
        let gap = 14.0;
        let card_dim = ((w - gap * 2.0) / 3.0).clamp(80.0, 176.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for _ in 0..3 {
                let (c_rect, _) =
                    ui.allocate_exact_size(vec2(card_dim, card_dim), Sense::hover());
                controls::m3e_skeleton_rect(ui, c_rect, CornerRadius::same(20), true, palette);
            }
        });
        ui.add_space(22.0);

        // 5 spacious track row placeholders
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

            let dur_rect = Rect::from_min_size(
                pos2((row_rect.right() - 48.0).max(text_left + title_w + 8.0), row_rect.center().y - 6.0),
                vec2(44.0, 12.0),
            );
            controls::m3e_skeleton_rect(ui, dur_rect, CornerRadius::same(6), true, palette);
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



fn render_browse_page(
    ui: &mut egui::Ui,
    m3e_theme: &BongTheme,
    classic: &mut ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    dest: M3eDestination,
    reset_scroll: bool,
) -> (ViewsActions, bool) {
    let mut config_changed = false;
    let actions = if let Some(playlist_page) = input.playlist_page {
        render_playlist_view_with_drag(
            ui,
            m3e_theme,
            input.state,
            playlist_page,
            input.liked_ids,
            input.downloads,
            reset_scroll,
            input.artwork,
            Some(input.row_drag),
        )
        .0
    } else if let Some(artist_page) = input.artist_page {
        render_artist_view_with_drag(
            ui,
            m3e_theme,
            input.state,
            artist_page,
            input.liked_ids,
            reset_scroll,
            input.artwork,
            Some(input.row_drag),
        )
        .0
    } else {
        match dest {
            M3eDestination::Bento | M3eDestination::Home => render_home_view_with_drag(
                ui,
                m3e_theme,
                input.state,
                input.liked_ids,
                input.history,
                false,
                input.home_feed,
                input.account.is_signed_in(),
                classic.appearance.language,
                reset_scroll,
                input.artwork,
                Some(input.row_drag),
                false,
            )
            .0,
            M3eDestination::Explore => render_explore_view_with_drag(
                ui,
                m3e_theme,
                input.state,
                input.explore_state,
                input.liked_ids,
                reset_scroll,
                input.artwork,
                Some(input.row_drag),
                false,
            )
            .0,
            M3eDestination::Feed => render_feed_view_with_drag(
                ui,
                m3e_theme,
                input.state,
                input.account,
                input.feed_state,
                input.liked_ids,
                input.downloads,
                reset_scroll,
                input.artwork,
                Some(input.row_drag),
                false,
            )
            .0,
            M3eDestination::Search => render_search_view_with_drag(
                ui,
                m3e_theme,
                input.state,
                input.search_state,
                input.is_searching,
                input.liked_ids,
                input.artwork,
                input.status_msg,
                input.error_msg,
                input.has_dismissable_error,
                reset_scroll,
                Some(input.row_drag),
                false,
            )
            .0,
            M3eDestination::Library => render_library_view_with_drag(
                ui,
                m3e_theme,
                input.state,
                classic.library_subtab,
                input.account,
                input.liked_tracks,
                input.liked_ids,
                input.history,
                input.downloads,
                reset_scroll,
                input.artwork,
                Some(input.row_drag),
                false,
            )
            .0,
            M3eDestination::Settings => {
                let (acts, _scrolled, _id, changed) = render_settings_view_with_downloads(
                    ui,
                    m3e_theme,
                    input.state,
                    &mut classic.appearance,
                    &mut classic.settings_tab,
                    input.ram,
                    input.gpu_adapter_name,
                    reset_scroll,
                    Some((input.cache_storage, input.data_dir, &mut classic.cache_status)),
                    Some(input.downloads),
                );
                config_changed = changed;
                acts
            }
        }
    };
    (actions, config_changed)
}

#[derive(Clone, Copy)]
enum WindowCtrlKind {
    Minimize,
    Maximize,
    Close,
}

fn render_window_ctrl_button(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    kind: WindowCtrlKind,
    window_maximized: bool,
    win_actions: &mut WindowActions,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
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
            WindowCtrlKind::Minimize | WindowCtrlKind::Maximize => {
                unorm_tint(palette.on_surface, if down { 0.14 } else { 0.08 })
            }
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(14), fill);
    }

    let fg = match kind {
        WindowCtrlKind::Close if hovered || down => Color32::WHITE,
        _ => palette.on_surface_variant,
    };
    let c = rect.center();
    let stroke = Stroke::new(1.2_f32, fg);
    match kind {
        WindowCtrlKind::Minimize => {
            ui.painter()
                .line_segment([pos2(c.x - 4.5, c.y), pos2(c.x + 4.5, c.y)], stroke);
        }
        WindowCtrlKind::Maximize => {
            if window_maximized {
                let front = Rect::from_min_max(pos2(c.x - 4.5, c.y - 2.5), pos2(c.x + 2.5, c.y + 4.5));
                ui.painter()
                    .rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Middle);
                ui.painter()
                    .line_segment([pos2(c.x - 2.5, c.y - 4.5), pos2(c.x + 4.5, c.y - 4.5)], stroke);
                ui.painter()
                    .line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 2.5)], stroke);
            } else {
                let sq = Rect::from_min_max(pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 4.5));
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

fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == egui::FontFamily::Name("bold".into()))
    })
}

fn font_bold(ctx: &egui::Context, size: f32) -> egui::FontId {
    if has_custom_fonts(ctx) {
        bold(size)
    } else {
        egui::FontId::new(size, egui::FontFamily::Proportional)
    }
}

fn font_medium(ctx: &egui::Context, size: f32) -> egui::FontId {
    if has_custom_fonts(ctx) {
        medium(size)
    } else {
        egui::FontId::new(size, egui::FontFamily::Proportional)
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
    style.visuals.panel_fill = palette.surface;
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
    style.visuals.window_corner_radius = CornerRadius::same(20);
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
        .insert(egui::TextStyle::Heading, font_bold(ctx, 20.0));
    style
        .text_styles
        .insert(egui::TextStyle::Body, regular(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font_medium(ctx, 13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, regular(12.0));
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(12.5, egui::FontFamily::Monospace),
    );

    ctx.set_style(style);
}

fn bong_theme_from_m3e_palette(
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    anim_speed: f32,
) -> BongTheme {
    let mut classic: ClassicPreset = PresetId::BetterYtm.spec();
    classic.player_bar_floating = false;
    classic.bar_height = 0.0;
    classic.page_top_inset = 16.0;
    classic.card_radius = 16;
    classic.thumb_radius = 10;
    classic.cover_radius = 18;
    classic.panel_radius = 20;
    classic.menu_radius = 16;
    classic.chip_radius = 16;
    classic.menu_color = None;
    classic.all_bold = false;

    BongTheme {
        lang,
        preset: ThemePreset::M3eTonal,
        classic,
        is_light: !is_dark,
        chrome_t: 0.0,
        accent_controls: true,
        classic_titlebar: false,
        centered_search_bar: false,
        seek_knob_always: false,
        anim_bg: false,
        bg_speed: 0.0,
        bg_brightness: 1.0,
        flat_bg: true,
        flat_color: Some(palette.surface),
        sync_page_bg: false,
        glass_on: false,
        dim_bright: false,
        anim_speed,
        surface: palette.surface,
        surface_container_low: palette.surface_container_low,
        surface_container: palette.surface_container,
        surface_container_high: palette.surface_container_high,
        surface_container_highest: palette.surface_container_highest,
        primary: palette.primary,
        on_primary: palette.on_primary,
        primary_container: palette.primary_container,
        on_primary_container: palette.on_primary_container,
        secondary_container: palette.secondary_container,
        on_secondary_container: palette.on_secondary_container,
        on_surface: palette.on_surface,
        on_surface_variant: palette.on_surface_variant,
        text_faint: mix_rgb(palette.on_surface_variant, palette.surface, 0.25),
        active_title: palette.primary,
        error: palette.error,
        error_container: palette.error_container,
    }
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
    use bong::models::{CrossfadeStyle, RepeatMode};
    use egui::Shape;

    use super::*;
    use crate::cache;
    use crate::ui::artwork::ArtworkCache;
    use crate::ui::seek_wheel::SeekWheel;
    use crate::ui::state::{
        AccountUiState, DownloadsUiState, ExploreState, FeedState, HomeFeedState, SearchState,
    };
    use crate::ui::volume_wheel::VolumeWheel;
    use crate::ui::wallpaper::WallpaperBackdrop;

    #[test]
    fn palette_memo_cache_skips_recompute_when_inputs_unchanged_and_updates_on_change() {
        let mut cache = PaletteMemoCache::new();
        assert_eq!(cache.recompute_count(), 0);

        let k1 = PaletteCacheKey {
            seed: DEFAULT_M3E_SEED,
            scheme: M3eColorScheme::Expressive,
            contrast: M3eContrast::Standard,
            is_dark: true,
        };
        let p1 = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(*cache.current(), p1);

        // Identical key must skip palette recomputation.
        let p1_again = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(p1_again, p1);

        // Changing seed, scheme, contrast, or is_dark must trigger recomputation.
        let k2 = PaletteCacheKey {
            seed: [0x44, 0x88, 0xEE],
            ..k1
        };
        let p2 = *cache.get_or_update(k2);
        assert_eq!(cache.recompute_count(), 2);
        assert_ne!(p2.primary, p1.primary);

        let k3 = PaletteCacheKey {
            scheme: M3eColorScheme::Monochrome,
            ..k2
        };
        let _ = cache.get_or_update(k3);
        assert_eq!(cache.recompute_count(), 3);

        let k4 = PaletteCacheKey {
            contrast: M3eContrast::High,
            ..k3
        };
        let _ = cache.get_or_update(k4);
        assert_eq!(cache.recompute_count(), 4);

        let k5 = PaletteCacheKey {
            is_dark: false,
            ..k4
        };
        let p5 = *cache.get_or_update(k5);
        assert_eq!(cache.recompute_count(), 5);
        assert_ne!(p5.surface, p2.surface);
    }

    #[test]
    fn m3e_shell_idle_state_reports_zero_repaint_and_emits_zero_blur_callbacks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = AudioState {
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
        };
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

        assert!(
            !shell.needs_repaint(),
            "idle settled M3E shell must report needs_repaint == false"
        );
        assert!(
            !out.shapes
                .iter()
                .any(|cs| matches!(cs.shape, Shape::Callback(_))),
            "M3E shell must emit zero Kawarp/blur Shape::Callback items"
        );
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
        assert!(shell.wallpaper_state.has_buffers());
        let prev_gen = shell.wallpaper_gen;

        shell.release_wallpaper_buffers();

        assert!(!shell.wallpaper_state.has_buffers());
        assert_eq!(shell.wallpaper_gen, prev_gen.wrapping_add(1));
        assert!(!shell.wallpaper_loading);
        assert_eq!(shell.wallpaper_state.dominant_seed(), Some([30, 180, 120]));
        assert_eq!(
            shell.wallpaper_state.source_path(),
            Some(r"C:\Wallpapers\forest.png")
        );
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
}
