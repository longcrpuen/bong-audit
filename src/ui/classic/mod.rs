pub mod arrive;
pub mod backdrop;
pub mod chrome;
pub mod icons;
pub mod mini_player;
pub mod now_playing;
pub mod pages;
pub mod player_bar;
pub mod preset;
pub mod queue;
pub mod search_bar;
pub mod shelf;
pub mod theme;
pub mod toast;
pub mod vector;
pub mod widgets;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bong::audio::{AudioState, ProcessMemoryMb};
use bong::models::{ChartKind, PlayHistoryEntry, Track};
use egui::{Color32, Id};

use crate::cache;
use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::backdrop::CoverBackdrop;
use crate::ui::classic::chrome::{
    RAIL_COLLAPSED_W, RAIL_EXPANDED_W, central_fill, paint_ambient_backdrop_ex,
    paint_page_top_fade, render_floating_search_header, render_nav_rail_with_overlay,
    render_window_controls_with_account,
};
use crate::ui::classic::now_playing::{
    NOW_PLAYING_ANIM_SECS, NowPlayingTransition, NpTab, np_covers_page,
    render_now_playing_sheet_full, step_now_playing_state,
};
use crate::ui::classic::pages::{
    artist::render_artist_view_with_drag, explore::render_explore_view_with_drag,
    feed::render_feed_view_with_drag, home::render_home_view_with_drag,
    library::render_library_view_with_drag, playlist::render_playlist_view_with_drag,
    search::render_search_view_with_drag, settings::render_settings_view_with_mascot,
};
use crate::ui::classic::player_bar::{
    DISC_ANGLE_KEY, DISC_SLIDE_ANIM_KEY, compute_floating_bar_rect, render_player_bar_ex,
};
use crate::ui::classic::preset::{
    AppearanceConfig, BgAnimGuardInput, read_windows_accent_color,
    read_windows_apps_use_light_theme, should_animate_bg, should_spin_disc,
};
use crate::ui::classic::queue::render_queue_drawer_with_drag;
use crate::ui::classic::theme::{BongTheme, ThemePreset, np_chrome_t};
use crate::ui::classic::toast::render_toast;
use crate::ui::fonts::install_fonts;
use crate::ui::row_drag::{self, RowDrag};
use crate::ui::seek_wheel::SeekWheel;
use crate::ui::state::{
    AccountUiState, ArtistPageState, ArtistSubTab, DetailKindKey, DownloadsUiState, ExploreState,
    FeedState, HomeFeedState, LibrarySubTab, MascotSlots, NavDestination, PlayerBarActions,
    PlaylistPageState, SearchBarAction, SearchBarState, SearchState, SearchTab, SeekLatchState,
    SettingsTab, ToastState, ToastUndoAction, ViewKey, ViewsActions, WindowActions,
};
use crate::ui::volume_wheel::VolumeWheel;
use crate::ui::wallpaper::WallpaperBackdrop;
use crate::ui::window_frame::handle_edge_resize_hit_targets;

const RAIL_ANIM_SECS: f32 = 0.18;

pub struct ClassicFrameInput<'a> {
    pub state: &'a AudioState,
    pub audio_level: f32,
    pub account: &'a mut AccountUiState,
    pub feed_state: &'a FeedState,
    pub liked_ids: &'a HashSet<u64>,
    pub liked_tracks: &'a [Track],
    pub history: &'a [PlayHistoryEntry],
    pub home_feed: &'a HomeFeedState,
    pub np_related_tracks: &'a [Track],
    pub np_artist_tracks: &'a [Track],
    pub np_related_loading: bool,
    pub explore_state: &'a ExploreState,
    pub search_state: &'a SearchState,
    pub artist_page: Option<&'a ArtistPageState>,
    pub playlist_page: Option<&'a PlaylistPageState>,
    pub is_searching: bool,
    pub status_msg: &'a str,
    pub error_msg: Option<&'a str>,
    pub has_dismissable_error: bool,
    pub ram: ProcessMemoryMb,
    pub gpu_adapter_name: &'a str,
    pub window_maximized: bool,
    pub window_fullscreen: bool,
    pub window_visible: bool,
    pub window_minimized: bool,
    pub theme_preset: ThemePreset,
    pub wallpaper_path: Option<&'a str>,
    pub wallpaper_backdrop: &'a mut WallpaperBackdrop,
    pub artwork: &'a mut ArtworkCache,
    pub row_drag: &'a mut Option<RowDrag>,
    pub volume_wheel: &'a mut VolumeWheel,
    pub seek_wheel: &'a mut SeekWheel,
    pub cache_storage: &'a mut cache::Storage,
    pub data_dir: &'a Path,
    pub downloads: &'a mut DownloadsUiState,
}

#[derive(Default)]
pub struct ClassicFrameOutput {
    pub win_actions: WindowActions,
    pub player_actions: PlayerBarActions,
    pub view_actions: ViewsActions,
    pub submit_search_query: Option<String>,
    pub nav_switched: Option<NavDestination>,
    pub toast_undo: Option<ToastUndoAction>,
    pub debounce_repaint: Option<Duration>,
}

pub struct ClassicShell {
    pub theme: BongTheme,
    pub appearance: AppearanceConfig,
    pub config_path: Option<PathBuf>,
    pub sys_accent: Color32,
    pub sys_light: bool,
    pub bg_time: f64,
    pub last_frame_at: Instant,
    pub applied_zoom: f32,
    pub last_theme_accent: Option<Color32>,
    pub mascot_slots: MascotSlots,
    pub mascot: crate::ui::mascot::MascotEngine,
    pub nav: NavDestination,
    pub library_subtab: LibrarySubTab,
    pub settings_tab: SettingsTab,
    pub pending_scroll_reset: bool,
    pub rail_expanded: bool,
    pub rail_width: f32,
    pub rail_anim_start: Option<(f32, f32, Instant)>,
    pub last_view_key: ViewKey,
    pub arrive_active: bool,
    pub shelf_scroll_active: bool,
    pub row_drag_active: bool,
    pub queue_drawer_open: bool,
    pub queue_drawer_animating: bool,
    pub now_playing_open: bool,
    pub prev_np_sheet_visible: bool,
    pub now_playing_animating: bool,
    pub np_tab: NpTab,
    pub np_transition: NowPlayingTransition,
    pub page_backdrop: CoverBackdrop,
    pub np_backdrop: CoverBackdrop,
    pub backdrop_animating: bool,
    pub bg_drift_active: bool,
    pub disc_spin_active: bool,
    pub disc_slide_animating: bool,
    pub toast: ToastState,
    pub search_bar: SearchBarState,
    pub seek_latch: SeekLatchState,
    pub cache_status: Option<String>,
    pub tab_changed_this_frame: bool,
    pub last_search_header_visible: bool,
    pub last_vertical_scroll_id: Option<Id>,
    pub mini_player: bool,
    mini_app_palette_cache: crate::ui::m3e::shell::PaletteMemoCache,
    mini_album_palette_cache: crate::ui::m3e::shell::PaletteMemoCache,
    mini_album_seed_cache: Option<(u64, String, [u8; 3])>,
}

impl ClassicShell {
    pub fn new(config_path: Option<PathBuf>) -> Self {
        let mut appearance = config_path
            .as_deref()
            .map(AppearanceConfig::load)
            .unwrap_or_default();
        appearance.sanitize();
        let sys_accent = read_windows_accent_color();
        let sys_light = read_windows_apps_use_light_theme();
        let theme = BongTheme::from_appearance(&appearance, None, sys_accent, sys_light);
        let applied_zoom = appearance.ui_zoom;
        let now = Instant::now();
        let explore_vibe = bong::models::EXPLORE_VIBES[0].id;
        let explore_genre = bong::models::EXPLORE_GENRES[0].id;

        Self {
            theme,
            appearance,
            config_path,
            sys_accent,
            sys_light,
            bg_time: 0.0,
            last_frame_at: now,
            applied_zoom,
            last_theme_accent: None,
            mascot_slots: MascotSlots::default(),
            mascot: crate::ui::mascot::MascotEngine::default(),
            nav: NavDestination::Home,
            library_subtab: LibrarySubTab::History,
            settings_tab: SettingsTab::default(),
            pending_scroll_reset: false,
            rail_expanded: true,
            rail_width: RAIL_EXPANDED_W,
            rail_anim_start: None,
            last_view_key: ViewKey {
                nav: NavDestination::Home,
                library_subtab: LibrarySubTab::History,
                settings_tab: SettingsTab::default(),
                explore_kind: ChartKind::Top,
                explore_genre,
                explore_vibe,
                search_tab: SearchTab::All,
                artist_tab: ArtistSubTab::TopTracks,
                detail: DetailKindKey::None,
                search_gen: 0,
            },
            arrive_active: false,
            shelf_scroll_active: false,
            row_drag_active: false,
            queue_drawer_open: false,
            queue_drawer_animating: false,
            now_playing_open: false,
            prev_np_sheet_visible: false,
            now_playing_animating: false,
            np_tab: NpTab::UpNext,
            np_transition: NowPlayingTransition::default(),
            page_backdrop: CoverBackdrop::new("page-backdrop"),
            np_backdrop: CoverBackdrop::new("np-backdrop"),
            backdrop_animating: false,
            bg_drift_active: false,
            disc_spin_active: false,
            disc_slide_animating: false,
            toast: ToastState::default(),
            search_bar: SearchBarState::default(),
            seek_latch: SeekLatchState::default(),
            cache_status: None,
            tab_changed_this_frame: false,
            last_search_header_visible: true,
            last_vertical_scroll_id: None,
            mini_player: false,
            mini_app_palette_cache: crate::ui::m3e::shell::PaletteMemoCache::new(),
            mini_album_palette_cache: crate::ui::m3e::shell::PaletteMemoCache::new(),
            mini_album_seed_cache: None,
        }
    }

    pub fn current_view_key(
        &self,
        explore_state: &ExploreState,
        search_state: &SearchState,
        artist_page: Option<&ArtistPageState>,
        playlist_page: Option<&PlaylistPageState>,
    ) -> ViewKey {
        let detail = if let Some(pl) = playlist_page {
            DetailKindKey::Playlist(pl.playlist.id)
        } else if self.nav == NavDestination::Artist {
            artist_page.map_or(DetailKindKey::None, |p| DetailKindKey::Artist(p.artist.id))
        } else {
            DetailKindKey::None
        };
        let search_gen = if self.nav == NavDestination::Search && playlist_page.is_none() {
            search_state.request_gen
        } else {
            0
        };
        ViewKey {
            nav: self.nav,
            library_subtab: self.library_subtab,
            settings_tab: self.settings_tab,
            explore_kind: explore_state.kind,
            explore_genre: explore_state.selected_genre_id,
            explore_vibe: explore_state.selected_vibe_id,
            search_tab: search_state.active_tab,
            artist_tab: artist_page.map_or(ArtistSubTab::TopTracks, |p| p.active_tab),
            detail,
            search_gen,
        }
    }

    pub fn apply_initial(&self, ctx: &egui::Context) {
        install_fonts(ctx, self.appearance.resolved_font(), self.theme.classic.all_bold);
        ctx.set_zoom_factor(self.appearance.ui_zoom);
        self.theme.apply(ctx);
    }

    /// Drops GPU-backed backdrop & SVG atlas handles after a D3D11 device-lost rebuild.
    pub fn clear_gpu_textures(&mut self, ctx: &egui::Context) {
        self.page_backdrop.clear_gpu_textures();
        self.np_backdrop.clear_gpu_textures();
        crate::ui::classic::vector::reset_icon_atlas(ctx);
        crate::ui::fonts::reset_font_cache(ctx);
    }

    pub fn sync_appearance(
        &mut self,
        ctx: &egui::Context,
        raw_cover_accent: Option<Color32>,
        theme_preset: ThemePreset,
        force_update: bool,
    ) {
        if theme_preset == ThemePreset::LinuxRice {
            return;
        }
        if force_update || raw_cover_accent != self.last_theme_accent {
            self.appearance.sanitize();
            self.last_theme_accent = raw_cover_accent;
            self.theme = BongTheme::from_appearance(
                &self.appearance,
                raw_cover_accent,
                self.sys_accent,
                self.sys_light,
            );
            self.theme.apply(ctx);
        }
        install_fonts(ctx, self.appearance.resolved_font(), self.theme.classic.all_bold);
        let target_zoom = if self.mini_player {
            1.0
        } else {
            self.appearance.ui_zoom
        };
        if (target_zoom - self.applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(target_zoom);
            self.applied_zoom = target_zoom;
        }
        if force_update {
            self.save_config();
            ctx.request_repaint();
        }
    }

    pub fn save_config(&mut self) {
        self.appearance.sanitize();
        if let Some(ref path) = self.config_path {
            self.appearance.save(path);
        }
    }

    pub fn has_active_animation(&self) -> bool {
        self.arrive_active
            || self.row_drag_active
            || self.rail_anim_start.is_some()
            || self.queue_drawer_animating
            || self.now_playing_animating
            || self.disc_slide_animating
            || self.mascot.is_transitioning()
    }

    pub fn has_active_scroll(&self) -> bool {
        self.shelf_scroll_active
    }

    /// Returns `true` while a backdrop color/cover crossfade or Now Playing accent transition is active.
    pub fn is_backdrop_animating(&self) -> bool {
        self.backdrop_animating
    }

    /// Animations that only update the `Kawarp` backdrop / vinyl spin / buffering indicator
    /// (paced at `PaceMode::Shader` ~28 ms / 36 FPS on 144 Hz when focused, 4 FPS unfocused, 0 FPS paused).
    pub fn is_shader_only_animating(&self) -> bool {
        self.backdrop_animating || self.bg_drift_active || self.disc_spin_active
    }

    pub fn take_tab_changed(&mut self) -> bool {
        std::mem::take(&mut self.tab_changed_this_frame)
    }

    pub fn render_frame(
        &mut self,
        ctx: &egui::Context,
        input: ClassicFrameInput<'_>,
    ) -> ClassicFrameOutput {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame_at = now;
        let now_secs = ctx.input(|i| i.time);

        arrive::begin_frame_with_speed(ctx, self.theme.anim_speed);
        shelf::begin_frame(ctx);
        row_drag::begin_frame(ctx);
        crate::ui::classic::vector::set_active_preset(ctx, self.theme.classic.id);
        widgets::set_frame_download_status(ctx, std::sync::Arc::clone(&input.downloads.status_map));
        if self.nav != NavDestination::Settings || self.settings_tab != SettingsTab::System {
            input.downloads.confirm_clear_all = false;
        }

        if input.theme_preset == ThemePreset::LinuxRice {
            let had_tex = input.wallpaper_backdrop.has_texture();
            let seed = input
                .wallpaper_backdrop
                .ensure_loaded(ctx, input.wallpaper_path);
            if !had_tex {
                self.theme = BongTheme::linux_rice_from_seed(seed);
                self.theme.lang = self.appearance.language;
                self.theme.apply(ctx);
            } else {
                self.theme.lang = self.appearance.language;
            }
            if !self.mini_player {
                input.wallpaper_backdrop.paint(ctx);
            }
        } else if input.wallpaper_backdrop.has_texture() {
            input.wallpaper_backdrop.clear();
        }

        let display_track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref());
        let cover_url = display_track.and_then(|t| t.artwork_url.as_deref());
        if let Some(u) = cover_url {
            let _ = input.artwork.get_or_request(ctx, u);
        }
        let raw_cover_accent = cover_url.and_then(|u| input.artwork.accent_color(u));
        self.sync_appearance(ctx, raw_cover_accent, input.theme_preset, false);

        if self.mini_player {
            self.bg_drift_active = false;
            self.backdrop_animating = false;
            self.disc_spin_active = false;
            self.disc_slide_animating = false;
            self.queue_drawer_animating = false;
            self.now_playing_animating = false;
            self.arrive_active = false;
            self.shelf_scroll_active = false;
            self.row_drag_active = false;
            let is_dark = match self.appearance.theme_mode {
                preset::ThemeMode::Dark => true,
                preset::ThemeMode::Light => false,
                preset::ThemeMode::System => !self.sys_light,
            };
            let preset = self.appearance.m3e.color_preset;
            let effective_scheme = if preset == bong::config::M3eColorPreset::Monochrome {
                bong::config::M3eColorScheme::Monochrome
            } else {
                self.appearance.m3e.color_scheme
            };
            let app_key = crate::ui::m3e::shell::PaletteCacheKey {
                seed: preset.seed_rgb(),
                preset: Some(preset),
                scheme: effective_scheme,
                contrast: self.appearance.m3e.contrast,
                is_dark,
            };
            let app_palette = *self.mini_app_palette_cache.get_or_update(app_key);
            let album_palette = if self.appearance.m3e.mini_player_bg_mode
                == bong::config::PlayerSurfaceBgMode::AlbumArtTonal
            {
                let seed_opt = if let (Some(track), Some(url)) = (display_track, cover_url) {
                    if let Some((cid, ref curl, cseed)) = self.mini_album_seed_cache {
                        if cid == track.id && curl == url {
                            Some(cseed)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                    .or_else(|| {
                        let s = crate::ui::m3e::decor_system::extract_cover_seed_from_artwork(
                            input.artwork,
                            url,
                        )?;
                        self.mini_album_seed_cache = Some((track.id, url.to_string(), s));
                        Some(s)
                    })
                } else {
                    None
                };
                seed_opt.map(|art_seed| {
                    let art_key = crate::ui::m3e::shell::PaletteCacheKey {
                        seed: art_seed,
                        preset: None,
                        scheme: bong::config::M3eColorScheme::Expressive,
                        contrast: self.appearance.m3e.contrast,
                        is_dark,
                    };
                    *self.mini_album_palette_cache.get_or_update(art_key)
                })
            } else {
                None
            };
            let mut bg_config_changed = false;
            let (player_actions, win_actions) = mini_player::render_mini_player_with_bg(
                ctx,
                &self.theme,
                input.state,
                input.liked_ids,
                input.artwork,
                &mut self.seek_latch,
                Some(input.seek_wheel),
                now,
                Some(mini_player::MiniPlayerBgOpts {
                    m3e_cfg: &mut self.appearance.m3e,
                    app_palette: &app_palette,
                    album_palette: album_palette.as_ref(),
                    is_dark,
                    config_changed: &mut bg_config_changed,
                }),
            );
            if bg_config_changed {
                self.save_config();
            }
            return ClassicFrameOutput {
                win_actions,
                player_actions,
                ..Default::default()
            };
        }

        // Step Now Playing visibility & accent BEFORE Search Bar check (Bug 1 root fix).
        let preset_idle_accent = self.theme.classic.preset_idle_accent(self.sys_accent);
        let np_step = step_now_playing_state(
            ctx,
            &self.theme,
            input.state,
            raw_cover_accent,
            preset_idle_accent,
            self.now_playing_open,
            &mut self.np_transition,
        );
        if self.prev_np_sheet_visible && !np_step.sheet_visible {
            ctx.request_repaint();
        }
        self.prev_np_sheet_visible = np_step.sheet_visible;

        self.bg_drift_active = input.theme_preset != ThemePreset::LinuxRice
            && should_animate_bg(BgAnimGuardInput {
                anim_bg: self.theme.anim_bg,
                flat_bg: self.theme.flat_bg,
                ambient_cover_sync: self.theme.classic.ambient_cover_sync
                    && (self.theme.sync_page_bg
                        || self.now_playing_open
                        || self.theme.classic.cover_on_pages(self.theme.flat_bg)),
                bg_speed: self.theme.bg_speed,
                is_playing: input.state.is_playing,
                has_track: input.state.active_track.is_some(),
                window_visible: input.window_visible,
                window_minimized: input.window_minimized,
            });
        if self.bg_drift_active {
            backdrop::advance_bg_time_reactive(
                &mut self.bg_time,
                f64::from(dt),
                self.theme.bg_speed,
                input.audio_level,
                1.0,
                true,
            );
        }

        self.disc_spin_active = should_spin_disc(
            self.theme.classic.disc_secs,
            input.state.is_playing,
            input.state.active_track.is_some(),
            input.window_visible,
            input.window_minimized,
        );
        if let (true, Some(secs)) = (self.disc_spin_active, self.theme.classic.disc_secs) {
            let id = Id::new(DISC_ANGLE_KEY);
            let a: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
            let next = (a + dt * (std::f32::consts::TAU / secs.max(1.0))) % std::f32::consts::TAU;
            ctx.data_mut(|d| d.insert_temp(id, next));
        }

        let np_opaque_fullscreen = np_step.sheet_visible && np_covers_page(np_step.slide_t);

        let mut page_bd_animating = false;
        if !np_opaque_fullscreen && input.theme_preset != ThemePreset::LinuxRice {
            let small_img = cover_url.and_then(|u| input.artwork.small_image(u).cloned());
            page_bd_animating = paint_ambient_backdrop_ex(
                ctx,
                &self.theme,
                Some(np_step.accent),
                raw_cover_accent,
                self.bg_time,
                input.audio_level,
                input.state.is_playing,
                cover_url,
                small_img.as_ref(),
                &mut self.page_backdrop,
                now_secs,
            );
            if page_bd_animating {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        }

        let mut out = ClassicFrameOutput::default();
        self.mascot_slots = MascotSlots::default();

        // 1) Player Bar
        let bar_reserve_h = self.theme.player_bar_reserve_height();
        let queue_btn_active = if self.now_playing_open {
            self.np_tab == NpTab::UpNext
        } else {
            self.queue_drawer_open
        };
        out.player_actions = if self.theme.classic.player_bar_floating {
            let float_rect = compute_floating_bar_rect(ctx.screen_rect(), &self.theme.classic);
            egui::Area::new(Id::new("bong_player_bar_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(float_rect.min)
                .default_size(float_rect.size())
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_min_size(float_rect.size());
                    ui.set_max_size(float_rect.size());
                    render_player_bar_ex(
                        ui,
                        &self.theme,
                        input.state,
                        input.liked_ids,
                        input.artwork,
                        queue_btn_active,
                        self.now_playing_open,
                        self.rail_width,
                        &mut self.mascot_slots,
                        &mut self.seek_latch,
                        Some(input.seek_wheel),
                        Some(input.volume_wheel),
                    )
                })
                .inner
        } else {
            let bar_panel_rect = egui::TopBottomPanel::bottom("bong_player_bar")
                .exact_height(bar_reserve_h)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ctx, |_| {})
                .response
                .rect;
            egui::Area::new(Id::new("bong_player_bar_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(bar_panel_rect.min)
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_max_size(egui::vec2(ctx.screen_rect().width(), bar_reserve_h));
                    render_player_bar_ex(
                        ui,
                        &self.theme,
                        input.state,
                        input.liked_ids,
                        input.artwork,
                        queue_btn_active,
                        self.now_playing_open,
                        self.rail_width,
                        &mut self.mascot_slots,
                        &mut self.seek_latch,
                        Some(input.seek_wheel),
                        Some(input.volume_wheel),
                    )
                })
                .inner
        };
        self.disc_slide_animating = input.window_visible
            && !input.window_minimized
            && ctx
                .data(|d| d.get_temp::<bool>(Id::new(DISC_SLIDE_ANIM_KEY)))
                .unwrap_or(false);

        // 2) Full-height Drag-Resizable Side Queue Drawer
        let drawer_bottom_reserve = if self.theme.classic.player_bar_floating {
            0.0
        } else {
            self.theme.bar_height()
        };
        let side_queue_open = self.queue_drawer_open && !self.now_playing_open;
        if !side_queue_open && !self.now_playing_open {
            *input.row_drag = None;
        }
        let (queue_actions, queue_close, queue_anim, queue_width_changed) =
            render_queue_drawer_with_drag(
                ctx,
                &self.theme,
                input.state,
                input.liked_ids,
                input.artwork,
                side_queue_open,
                drawer_bottom_reserve,
                &mut self.appearance.queue_drawer_width,
                &mut out.win_actions,
                Some(input.row_drag),
            );
        self.queue_drawer_animating = queue_anim;
        if queue_close {
            self.queue_drawer_open = false;
            ctx.request_repaint();
        }
        let mut appearance_changed = queue_width_changed;

        // 3) Full-bleed Nav Rail & CentralPanel (culled when opaque Fullscreen Now Playing covers 100%)
        let mut central_panel_rect = ctx.screen_rect();
        let (view_actions, page_scrolled) = if !np_opaque_fullscreen {
            let prev_rail_expanded = self.rail_expanded;
            let (nav_switched, go_home) = render_nav_rail_with_overlay(
                ctx,
                &self.theme,
                self.rail_width,
                &mut self.rail_expanded,
                &mut self.nav,
                &mut self.mascot_slots,
                &mut out.win_actions,
                input.playlist_page.is_some(),
            );
            if self.rail_expanded != prev_rail_expanded {
                let target_w = if self.rail_expanded {
                    RAIL_EXPANDED_W
                } else {
                    RAIL_COLLAPSED_W
                };
                self.rail_anim_start = Some((self.rail_width, target_w, now));
            }
            if let Some((from_w, to_w, started_at)) = self.rail_anim_start {
                let rail_secs = self.theme.scaled_anim_secs(RAIL_ANIM_SECS);
                let t = if rail_secs <= 0.001 {
                    1.0
                } else {
                    (now.saturating_duration_since(started_at).as_secs_f32() / rail_secs)
                        .clamp(0.0, 1.0)
                };
                let ease = 1.0 - (1.0 - t).powi(3);
                self.rail_width = from_w + (to_w - from_w) * ease;
                if t >= 1.0 {
                    self.rail_width = to_w;
                    self.rail_anim_start = None;
                }
            }
            if go_home {
                self.nav = NavDestination::Home;
                self.now_playing_open = false;
                self.pending_scroll_reset = true;
                self.tab_changed_this_frame = true;
                out.nav_switched = Some(NavDestination::Home);
            }
            if let Some(dest) = nav_switched {
                self.now_playing_open = false;
                self.pending_scroll_reset = true;
                self.tab_changed_this_frame = true;
                out.nav_switched = Some(dest);
            }

            let cur_view_key = self.current_view_key(
                input.explore_state,
                input.search_state,
                input.artist_page,
                input.playlist_page,
            );
            if cur_view_key != self.last_view_key {
                self.last_view_key = cur_view_key;
                self.pending_scroll_reset = true;
                self.tab_changed_this_frame = true;
                if self.nav != NavDestination::Settings {
                    self.cache_status = None;
                }
                arrive::page(ctx, now_secs);
            }

            let reset_scroll = std::mem::take(&mut self.pending_scroll_reset);
            let (actions, page_scrolled, scroll_id) = egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(central_fill(&self.theme))
                        .corner_radius(egui::CornerRadius {
                            nw: self.theme.classic.sheet.map_or(0, |[_, r]| r as u8),
                            ..egui::CornerRadius::ZERO
                        })
                        .stroke(egui::Stroke::NONE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    let panel_rect = ui.max_rect();
                    central_panel_rect = panel_rect;
                    // Gate source-page `row_drag` grips behind Queue Drawer visibility so normal
                    // 144 FPS browsing/scrolling registers zero extra `Sense::DRAG` hit targets.
                    let page_row_drag = side_queue_open.then_some(&mut *input.row_drag);
                    let (actions, page_scrolled, scroll_id) =
                        if let Some(playlist_page) = input.playlist_page {
                            render_playlist_view_with_drag(
                                ui,
                                &self.theme,
                                input.state,
                                playlist_page,
                                input.liked_ids,
                                input.downloads,
                                reset_scroll,
                                input.artwork,
                                page_row_drag,
                            )
                        } else {
                            match self.nav {
                                NavDestination::Home => render_home_view_with_drag(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    input.liked_ids,
                                    input.history,
                                    false,
                                    input.home_feed,
                                    input.account.is_signed_in(),
                                    self.appearance.language,
                                    reset_scroll,
                                    input.artwork,
                                    page_row_drag,
                                    side_queue_open,
                                ),
                                NavDestination::Explore => render_explore_view_with_drag(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    input.explore_state,
                                    input.liked_ids,
                                    reset_scroll,
                                    input.artwork,
                                    page_row_drag,
                                    side_queue_open,
                                ),
                                NavDestination::Feed => render_feed_view_with_drag(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    input.account,
                                    input.feed_state,
                                    input.liked_ids,
                                    input.downloads,
                                    reset_scroll,
                                    input.artwork,
                                    page_row_drag,
                                    side_queue_open,
                                ),
                                NavDestination::Search => render_search_view_with_drag(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    input.search_state,
                                    input.is_searching,
                                    input.liked_ids,
                                    input.artwork,
                                    input.status_msg,
                                    input.error_msg,
                                    input.has_dismissable_error,
                                    reset_scroll,
                                    page_row_drag,
                                    side_queue_open,
                                ),
                                NavDestination::Library => render_library_view_with_drag(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    self.library_subtab,
                                    input.account,
                                    input.liked_tracks,
                                    input.liked_ids,
                                    input.history,
                                    input.downloads,
                                    reset_scroll,
                                    input.artwork,
                                    page_row_drag,
                                    side_queue_open,
                                ),
                                NavDestination::Settings => {
                                    let (actions, scrolled, sid, changed) =
                                        render_settings_view_with_mascot(
                                            ui,
                                            &self.theme,
                                            input.state,
                                            &mut self.appearance,
                                            &mut self.settings_tab,
                                            input.ram,
                                            input.gpu_adapter_name,
                                            reset_scroll,
                                            Some((
                                                input.cache_storage,
                                                input.data_dir,
                                                &mut self.cache_status,
                                            )),
                                            Some(input.downloads),
                                            Some(&mut self.mascot),
                                        );
                                    if changed {
                                        appearance_changed = true;
                                    }
                                    (actions, scrolled, sid)
                                }
                                NavDestination::Artist => {
                                    if let Some(artist_page) = input.artist_page {
                                        render_artist_view_with_drag(
                                            ui,
                                            &self.theme,
                                            input.state,
                                            artist_page,
                                            input.liked_ids,
                                            reset_scroll,
                                            input.artwork,
                                            page_row_drag,
                                        )
                                    } else {
                                        render_home_view_with_drag(
                                            ui,
                                            &self.theme,
                                            input.state,
                                            input.liked_ids,
                                            input.history,
                                            false,
                                            input.home_feed,
                                            input.account.is_signed_in(),
                                            self.appearance.language,
                                            reset_scroll,
                                            input.artwork,
                                            page_row_drag,
                                            side_queue_open,
                                        )
                                    }
                                }
                            }
                        };

                    paint_page_top_fade(ui.painter(), panel_rect, &self.theme, page_scrolled);
                    (actions, page_scrolled, scroll_id)
                })
                .inner;
            self.last_vertical_scroll_id = Some(scroll_id);
            (actions, page_scrolled)
        } else {
            (ViewsActions::default(), 0.0)
        };

        // Bug 1 fix: ONLY gate Search Header on `!np_step.sheet_visible` — NEVER on `accent_blend < 1.0`.
        // Header stays under the sliding sheet until it fully covers the page (no frame-1 cut).
        self.last_search_header_visible = !np_opaque_fullscreen;
        let mut header_reload_clicked = false;
        let debounce_repaint = if !np_opaque_fullscreen {
            let (search_action, reload_clicked, debounce_repaint) = render_floating_search_header(
                ctx,
                &self.theme,
                central_panel_rect,
                &mut self.search_bar,
                input.is_searching,
                page_scrolled,
                &mut out.win_actions,
            );
            header_reload_clicked = reload_clicked;
            if let SearchBarAction::SubmitQuery(q) = search_action {
                out.submit_search_query = Some(q);
            }
            debounce_repaint
        } else {
            None
        };

        if appearance_changed {
            self.sync_appearance(ctx, raw_cover_accent, input.theme_preset, true);
        } else if view_actions.save_dsp_config {
            self.save_config();
        }

        let np_bottom_reserve = self.theme.bar_height();
        let (np_actions, np_close, np_extra_anim, np_bd_anim) = render_now_playing_sheet_full(
            ctx,
            &self.theme,
            input.state,
            input.liked_ids,
            input.artwork,
            np_step,
            &mut self.np_tab,
            input.np_related_tracks,
            input.np_artist_tracks,
            input.np_related_loading,
            input.window_fullscreen,
            np_bottom_reserve,
            &self.np_transition,
            &mut self.np_backdrop,
            &mut out.win_actions,
            self.bg_time,
            input.audio_level,
            Some(input.volume_wheel),
            Some(input.row_drag),
        );
        self.now_playing_animating = np_step.slide_animating || np_extra_anim;
        self.backdrop_animating = page_bd_animating || np_bd_anim || np_step.accent_animating;
        if np_close {
            self.now_playing_open = false;
            ctx.request_repaint();
        }

        out.toast_undo = render_toast(ctx, &self.theme, &mut self.toast, np_bottom_reserve, now);

        // Merge page actions first so Top Bar account popover actions are preserved.
        out.view_actions = merge_views_actions(queue_actions, view_actions, np_actions);
        out.view_actions.reload_page |= header_reload_clicked;

        let np_raw_t = ctx.animate_bool_with_time(
            Id::new("now-playing-overlay"),
            self.now_playing_open,
            self.theme.scaled_anim_secs(NOW_PLAYING_ANIM_SECS),
        );
        let win_ctrl_theme = self
            .theme
            .lerp_to_dark(np_chrome_t(self.theme.is_light, np_raw_t));
        render_window_controls_with_account(
            ctx,
            &win_ctrl_theme,
            input.window_maximized,
            np_step.avatar_alpha,
            input.account,
            input.artwork,
            &mut out.win_actions,
            &mut out.view_actions,
        );
        icons::render_unlike_hold_hint(ctx, &self.theme);
        let track_progress = if input.state.duration_ms > 0 {
            (input.state.position_ms as f32 / input.state.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let _ = crate::ui::mascot::render_mascot_overlay(
            ctx,
            &mut self.mascot,
            self.mascot_slots,
            crate::ui::mascot::MascotRenderTheme::from_classic(&self.theme),
            input.state.is_playing,
            !input.window_visible || input.window_minimized,
            track_progress,
        );
        if self.mascot.settings.enabled && input.window_visible && !input.window_minimized {
            crate::ui::m3e::layers::raise_mascot_layer_for_classic(ctx);
        }
        handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);

        out.win_actions.toggle_mini_player |= out.player_actions.toggle_mini_player;
        out.debounce_repaint = debounce_repaint;
        self.arrive_active = arrive::is_active(ctx);
        self.shelf_scroll_active = shelf::is_active(ctx);
        self.row_drag_active = row_drag::is_dragging(input.row_drag);
        out
    }
}

fn merge_views_actions(a: ViewsActions, b: ViewsActions, c: ViewsActions) -> ViewsActions {
    ViewsActions {
        set_queue_and_play: c
            .set_queue_and_play
            .or(b.set_queue_and_play)
            .or(a.set_queue_and_play),
        play_next: c.play_next.or(b.play_next).or(a.play_next),
        enqueue: c.enqueue.or(b.enqueue).or(a.enqueue),
        copy_url: c.copy_url.or(b.copy_url).or(a.copy_url),
        toggle_like: c.toggle_like.or(b.toggle_like).or(a.toggle_like),
        play_queue_index: c
            .play_queue_index
            .or(b.play_queue_index)
            .or(a.play_queue_index),
        remove_queue_index: c
            .remove_queue_index
            .or(b.remove_queue_index)
            .or(a.remove_queue_index),
        reorder_queue: c.reorder_queue.or(b.reorder_queue).or(a.reorder_queue),
        insert_queue_at: c
            .insert_queue_at
            .or(b.insert_queue_at)
            .or(a.insert_queue_at),
        clear_queue: a.clear_queue || b.clear_queue || c.clear_queue,
        clear_cache: a.clear_cache || b.clear_cache || c.clear_cache,
        play_history_entry: c
            .play_history_entry
            .or(b.play_history_entry)
            .or(a.play_history_entry),
        refresh_history: a.refresh_history || b.refresh_history || c.refresh_history,
        switch_library_subtab: c
            .switch_library_subtab
            .or(b.switch_library_subtab)
            .or(a.switch_library_subtab),
        select_explore_vibe: c
            .select_explore_vibe
            .or(b.select_explore_vibe)
            .or(a.select_explore_vibe),
        select_explore_kind: c
            .select_explore_kind
            .or(b.select_explore_kind)
            .or(a.select_explore_kind),
        select_explore_genre: c
            .select_explore_genre
            .or(b.select_explore_genre)
            .or(a.select_explore_genre),
        load_more_explore: a.load_more_explore || b.load_more_explore || c.load_more_explore,
        select_search_tab: c
            .select_search_tab
            .or(b.select_search_tab)
            .or(a.select_search_tab),
        load_more_search: c
            .load_more_search
            .or(b.load_more_search)
            .or(a.load_more_search),
        select_artist_tab: c
            .select_artist_tab
            .or(b.select_artist_tab)
            .or(a.select_artist_tab),
        load_more_artist_tab: c
            .load_more_artist_tab
            .or(b.load_more_artist_tab)
            .or(a.load_more_artist_tab),
        clear_error: a.clear_error || b.clear_error || c.clear_error,
        set_crossfade_ms: c
            .set_crossfade_ms
            .or(b.set_crossfade_ms)
            .or(a.set_crossfade_ms),
        set_crossfade_style: c
            .set_crossfade_style
            .or(b.set_crossfade_style)
            .or(a.set_crossfade_style),
        set_volume: c.set_volume.or(b.set_volume).or(a.set_volume),
        set_auto_radio_enabled: c
            .set_auto_radio_enabled
            .or(b.set_auto_radio_enabled)
            .or(a.set_auto_radio_enabled),
        set_instant_pause: c
            .set_instant_pause
            .or(b.set_instant_pause)
            .or(a.set_instant_pause),
        save_dsp_config: a.save_dsp_config || b.save_dsp_config || c.save_dsp_config,
        go_search: a.go_search || b.go_search || c.go_search,
        open_artist_detail: c
            .open_artist_detail
            .or(b.open_artist_detail)
            .or(a.open_artist_detail),
        open_artist_by_name: c
            .open_artist_by_name
            .or(b.open_artist_by_name)
            .or(a.open_artist_by_name),
        open_playlist_detail: c
            .open_playlist_detail
            .or(b.open_playlist_detail)
            .or(a.open_playlist_detail),
        play_playlist: c
            .play_playlist
            .or(b.play_playlist)
            .or(a.play_playlist),
        close_playlist_page: a.close_playlist_page || b.close_playlist_page || c.close_playlist_page,
        close_search_detail: a.close_search_detail || b.close_search_detail || c.close_search_detail,
        close_artist_page: a.close_artist_page || b.close_artist_page || c.close_artist_page,
        enqueue_all: c.enqueue_all.or(b.enqueue_all).or(a.enqueue_all),
        reload_page: a.reload_page || b.reload_page || c.reload_page,
        toggle_pause: a.toggle_pause || b.toggle_pause || c.toggle_pause,
        prev: a.prev || b.prev || c.prev,
        next: a.next || b.next || c.next,
        download_track: c.download_track.or(b.download_track).or(a.download_track),
        cancel_download: c.cancel_download.or(b.cancel_download).or(a.cancel_download),
        cancel_all_downloads: a.cancel_all_downloads
            || b.cancel_all_downloads
            || c.cancel_all_downloads,
        remove_download: c.remove_download.or(b.remove_download).or(a.remove_download),
        reveal_download: c.reveal_download.or(b.reveal_download).or(a.reveal_download),
        download_playlist_tracks: c
            .download_playlist_tracks
            .or(b.download_playlist_tracks)
            .or(a.download_playlist_tracks),
        open_downloads_dir: a.open_downloads_dir || b.open_downloads_dir || c.open_downloads_dir,
        clear_all_downloads: a.clear_all_downloads
            || b.clear_all_downloads
            || c.clear_all_downloads,
        start_signin_webview: a.start_signin_webview
            || b.start_signin_webview
            || c.start_signin_webview,
        submit_manual_token: c
            .submit_manual_token
            .or(b.submit_manual_token)
            .or(a.submit_manual_token),
        sign_out: a.sign_out || b.sign_out || c.sign_out,
        sync_account: a.sync_account || b.sync_account || c.sync_account,
        open_my_profile: a.open_my_profile || b.open_my_profile || c.open_my_profile,
        toggle_feed_reposts: a.toggle_feed_reposts
            || b.toggle_feed_reposts
            || c.toggle_feed_reposts,
        load_more_feed: a.load_more_feed || b.load_more_feed || c.load_more_feed,
        load_more_my_likes: a.load_more_my_likes || b.load_more_my_likes || c.load_more_my_likes,
        load_more_my_playlists: a.load_more_my_playlists
            || b.load_more_my_playlists
            || c.load_more_my_playlists,
        load_more_my_followings: a.load_more_my_followings
            || b.load_more_my_followings
            || c.load_more_my_followings,
    }
}
