pub mod arrive;
pub mod backdrop;
pub mod chrome;
pub mod icons;
pub mod now_playing;
pub mod pages;
pub mod player_bar;
pub mod preset;
pub mod queue;
pub mod search_bar;
pub mod theme;
pub mod toast;
pub mod vector;
pub mod widgets;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bong::audio::{AudioState, ProcessMemoryMb};
use bong::models::{PlayHistoryEntry, Track};
use egui::{Color32, Id};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::backdrop::CoverBackdrop;
use crate::ui::classic::chrome::{
    RAIL_COLLAPSED_W, RAIL_EXPANDED_W, central_fill, paint_ambient_backdrop_ex,
    paint_page_top_fade, render_floating_search_header, render_nav_rail, render_window_controls,
};
use crate::ui::classic::now_playing::{
    NowPlayingTransition, NpTab, render_now_playing_sheet, step_now_playing_state,
};
use crate::ui::classic::pages::{
    artist::render_artist_view, explore::render_explore_view, home::render_home_view,
    library::render_library_view, search::render_search_view, settings::render_settings_view,
};
use crate::ui::classic::player_bar::{DISC_ANGLE_KEY, compute_floating_bar_rect, render_player_bar};
use crate::ui::classic::preset::{
    AppearanceConfig, BgAnimGuardInput, read_windows_accent_color,
    read_windows_apps_use_light_theme, should_animate_bg, should_spin_disc,
};
use crate::ui::classic::queue::render_queue_drawer;
use crate::ui::classic::theme::{BongTheme, ThemePreset};
use crate::ui::classic::toast::render_toast;
use crate::ui::fonts::install_fonts;
use crate::ui::state::{
    ArtistPageState, DetailKindKey, ExploreState, LibrarySubTab, MascotSlots, NavDestination,
    PlayerBarActions, SearchBarAction, SearchBarState, SearchDetailView, SearchState,
    SeekLatchState, ToastState, ToastUndoAction, ViewKey, ViewsActions, WindowActions,
};
use crate::ui::wallpaper::WallpaperBackdrop;
use crate::ui::window_frame::handle_edge_resize_hit_targets;

const RAIL_ANIM_SECS: f32 = 0.18;

pub struct ClassicFrameInput<'a> {
    pub state: &'a AudioState,
    pub liked_ids: &'a HashSet<u64>,
    pub liked_tracks: &'a [Track],
    pub history: &'a [PlayHistoryEntry],
    pub home_recommendations: &'a [Track],
    pub home_recs_loading: bool,
    pub np_related_tracks: &'a [Track],
    pub np_artist_tracks: &'a [Track],
    pub np_related_loading: bool,
    pub explore_state: &'a ExploreState,
    pub search_state: &'a SearchState,
    pub artist_page: Option<&'a ArtistPageState>,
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
    pub nav: NavDestination,
    pub library_subtab: LibrarySubTab,
    pub pending_scroll_reset: bool,
    pub rail_expanded: bool,
    pub rail_width: f32,
    pub rail_anim_start: Option<(f32, f32, Instant)>,
    pub last_view_key: ViewKey,
    pub arrive_active: bool,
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
    pub toast: ToastState,
    pub search_bar: SearchBarState,
    pub seek_latch: SeekLatchState,
    pub tab_changed_this_frame: bool,
    pub last_search_header_visible: bool,
    pub last_vertical_scroll_id: Option<Id>,
    pub scene_generation: u64,
    last_screen_rect: egui::Rect,
    last_page_scroll_y: f32,
    last_queue_scroll_y: f32,
    last_scene_cover_url: Option<String>,
    last_page_bd_builds: u32,
    last_np_bd_builds: u32,
    last_scene_queue_open: bool,
    last_scene_np_open: bool,
    last_scene_np_tab: NpTab,
    last_scene_search_gen: u64,
    last_scene_loading_mask: u8,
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
            nav: NavDestination::Home,
            library_subtab: LibrarySubTab::History,
            pending_scroll_reset: false,
            rail_expanded: true,
            rail_width: RAIL_EXPANDED_W,
            rail_anim_start: None,
            last_view_key: ViewKey {
                nav: NavDestination::Home,
                library_subtab: LibrarySubTab::History,
                explore_vibe,
                detail: DetailKindKey::None,
                search_gen: 0,
            },
            arrive_active: false,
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
            toast: ToastState::default(),
            search_bar: SearchBarState::default(),
            seek_latch: SeekLatchState::default(),
            tab_changed_this_frame: false,
            last_search_header_visible: true,
            last_vertical_scroll_id: None,
            scene_generation: 1,
            last_screen_rect: egui::Rect::NOTHING,
            last_page_scroll_y: 0.0,
            last_queue_scroll_y: 0.0,
            last_scene_cover_url: None,
            last_page_bd_builds: 0,
            last_np_bd_builds: 0,
            last_scene_queue_open: false,
            last_scene_np_open: false,
            last_scene_np_tab: NpTab::UpNext,
            last_scene_search_gen: 0,
            last_scene_loading_mask: 0,
        }
    }

    pub fn current_view_key(
        &self,
        explore_state: &ExploreState,
        search_state: &SearchState,
        artist_page: Option<&ArtistPageState>,
    ) -> ViewKey {
        let detail = if self.nav == NavDestination::Artist {
            artist_page.map_or(DetailKindKey::None, |p| DetailKindKey::Artist(p.artist.id))
        } else {
            match &search_state.detail {
                None => DetailKindKey::None,
                Some(SearchDetailView::Playlist { playlist, .. }) => {
                    DetailKindKey::Playlist(playlist.id)
                }
            }
        };
        let search_gen = if self.nav == NavDestination::Search {
            search_state.request_gen
        } else {
            0
        };
        ViewKey {
            nav: self.nav,
            library_subtab: self.library_subtab,
            explore_vibe: explore_state.selected_vibe_id,
            detail,
            search_gen,
        }
    }

    pub fn apply_initial(&self, ctx: &egui::Context) {
        install_fonts(ctx, self.appearance.resolved_font(), self.theme.classic.all_bold);
        ctx.set_zoom_factor(self.appearance.ui_zoom);
        self.theme.apply(ctx);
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
        if (self.appearance.ui_zoom - self.applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(self.appearance.ui_zoom);
            self.applied_zoom = self.appearance.ui_zoom;
        }
        if force_update {
            if let Some(ref path) = self.config_path {
                self.appearance.save(path);
            }
            ctx.request_repaint();
        }
    }

    pub fn has_active_animation(&self) -> bool {
        self.arrive_active
            || self.rail_anim_start.is_some()
            || self.queue_drawer_animating
            || self.now_playing_animating
            || self.backdrop_animating
            || self.disc_spin_active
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

        arrive::begin_frame(ctx);

        if input.theme_preset == ThemePreset::LinuxRice {
            let had_tex = input.wallpaper_backdrop.has_texture();
            let seed = input
                .wallpaper_backdrop
                .ensure_loaded(ctx, input.wallpaper_path);
            if !had_tex {
                self.theme = BongTheme::linux_rice_from_seed(seed);
                self.theme.apply(ctx);
            }
            input.wallpaper_backdrop.paint(ctx);
        } else if input.wallpaper_backdrop.has_texture() {
            input.wallpaper_backdrop.clear();
        }

        let display_track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref());
        let cover_url = display_track.and_then(|t| t.artwork_url.clone());
        if let Some(u) = cover_url.as_deref() {
            let _ = input.artwork.get_or_request(ctx, u);
        }
        let raw_cover_accent = cover_url
            .as_deref()
            .and_then(|u| input.artwork.accent_color(u));
        self.sync_appearance(ctx, raw_cover_accent, input.theme_preset, false);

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
            backdrop::advance_bg_time(
                &mut self.bg_time,
                f64::from(dt),
                self.theme.bg_speed,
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

        let np_opaque_fullscreen = np_step.sheet_visible && np_step.slide_t >= 0.999;

        let mut page_bd_animating = false;
        if !np_opaque_fullscreen && input.theme_preset != ThemePreset::LinuxRice {
            let small_img = cover_url
                .as_deref()
                .and_then(|u| input.artwork.small_image(u).cloned());
            page_bd_animating = paint_ambient_backdrop_ex(
                ctx,
                &self.theme,
                Some(np_step.accent),
                raw_cover_accent,
                self.bg_time,
                cover_url.as_deref(),
                small_img.as_ref(),
                &mut self.page_backdrop,
                now_secs,
            );
            if page_bd_animating {
                ctx.request_repaint_after(Duration::from_millis(16));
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
                    render_player_bar(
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
                    render_player_bar(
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
                    )
                })
                .inner
        };

        // 2) Full-height Drag-Resizable Side Queue Drawer
        let drawer_bottom_reserve = if self.theme.classic.player_bar_floating {
            0.0
        } else {
            self.theme.bar_height()
        };
        let side_queue_open = self.queue_drawer_open && !self.now_playing_open;
        let (queue_actions, queue_close, queue_anim, queue_width_changed) = render_queue_drawer(
            ctx,
            &self.theme,
            input.state,
            input.liked_ids,
            input.artwork,
            side_queue_open,
            drawer_bottom_reserve,
            &mut self.appearance.queue_drawer_width,
            &mut out.win_actions,
        );
        self.queue_drawer_animating = queue_anim;
        if queue_close {
            self.queue_drawer_open = false;
            ctx.request_repaint();
        }
        let mut appearance_changed = queue_width_changed;

        // 3) Full-bleed Nav Rail & CentralPanel (culled when opaque Fullscreen Now Playing covers 100%)
        let mut central_panel_rect = ctx.screen_rect();
        let mut page_scrolled_y = self.last_page_scroll_y;
        let view_actions = if !np_opaque_fullscreen {
            let prev_rail_expanded = self.rail_expanded;
            let (nav_switched, go_home) = render_nav_rail(
                ctx,
                &self.theme,
                self.rail_width,
                &mut self.rail_expanded,
                &mut self.nav,
                &mut self.mascot_slots,
                &mut out.win_actions,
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

            let cur_view_key =
                self.current_view_key(input.explore_state, input.search_state, input.artist_page);
            if cur_view_key != self.last_view_key {
                self.last_view_key = cur_view_key;
                self.pending_scroll_reset = true;
                self.tab_changed_this_frame = true;
                arrive::page(ctx, now_secs);
            }

            let reset_scroll = std::mem::take(&mut self.pending_scroll_reset);
            let (actions, scroll_id) = egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(central_fill(&self.theme))
                        .stroke(egui::Stroke::NONE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    let panel_rect = ui.max_rect();
                    central_panel_rect = panel_rect;
                    let (actions, page_scrolled, scroll_id) = match self.nav {
                        NavDestination::Home => render_home_view(
                            ui,
                            &self.theme,
                            input.state,
                            input.liked_ids,
                            input.history,
                            false,
                            input.home_recommendations,
                            input.home_recs_loading,
                            reset_scroll,
                            input.artwork,
                        ),
                        NavDestination::Explore => render_explore_view(
                            ui,
                            &self.theme,
                            input.state,
                            input.explore_state,
                            input.liked_ids,
                            reset_scroll,
                            input.artwork,
                        ),
                        NavDestination::Search => render_search_view(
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
                        ),
                        NavDestination::Library => render_library_view(
                            ui,
                            &self.theme,
                            input.state,
                            self.library_subtab,
                            input.liked_tracks,
                            input.liked_ids,
                            input.history,
                            reset_scroll,
                            input.artwork,
                        ),
                        NavDestination::Settings => {
                            let (actions, scrolled, sid, changed) = render_settings_view(
                                ui,
                                &self.theme,
                                input.state,
                                &mut self.appearance,
                                input.ram,
                                input.gpu_adapter_name,
                                reset_scroll,
                            );
                            if changed {
                                appearance_changed = true;
                            }
                            (actions, scrolled, sid)
                        }
                        NavDestination::Artist => {
                            if let Some(artist_page) = input.artist_page {
                                render_artist_view(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    artist_page,
                                    input.liked_ids,
                                    reset_scroll,
                                    input.artwork,
                                )
                            } else {
                                render_home_view(
                                    ui,
                                    &self.theme,
                                    input.state,
                                    input.liked_ids,
                                    input.history,
                                    false,
                                    input.home_recommendations,
                                    input.home_recs_loading,
                                    reset_scroll,
                                    input.artwork,
                                )
                            }
                        }
                    };

                    page_scrolled_y = page_scrolled;
                    paint_page_top_fade(ui.painter(), panel_rect, &self.theme, page_scrolled);
                    (actions, scroll_id)
                })
                .inner;
            self.last_vertical_scroll_id = Some(scroll_id);
            actions
        } else {
            ViewsActions::default()
        };

        // Bug 1 fix: ONLY gate Search Header on `!np_step.sheet_visible` — NEVER on `accent_blend < 1.0`.
        self.last_search_header_visible = !np_step.sheet_visible;
        let mut header_reload_clicked = false;
        let debounce_repaint = if !np_step.sheet_visible {
            let (search_action, reload_clicked, debounce_repaint) = render_floating_search_header(
                ctx,
                &self.theme,
                central_panel_rect,
                &mut self.search_bar,
                input.is_searching,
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
        }

        let np_bottom_reserve = self.theme.bar_height();
        let (np_actions, np_close, np_extra_anim) = render_now_playing_sheet(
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
        );
        self.now_playing_animating = np_step.slide_animating || np_extra_anim;
        self.backdrop_animating = page_bd_animating || np_step.accent_animating;
        if np_close {
            self.now_playing_open = false;
            ctx.request_repaint();
        }

        out.toast_undo = render_toast(ctx, &self.theme, &mut self.toast, np_bottom_reserve, now);

        let win_ctrl_theme = if np_step.slide_t > 0.5 {
            self.theme.dark_for_now_playing()
        } else {
            self.theme
        };
        render_window_controls(ctx, &win_ctrl_theme, input.window_maximized, &mut out.win_actions);
        icons::render_unlike_hold_hint(ctx, &self.theme);
        handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);

        // Merge actions cleanly (queue -> page -> now playing; at most one set per frame).
        out.view_actions = merge_views_actions(queue_actions, view_actions, np_actions);
        out.view_actions.reload_page |= header_reload_clicked;
        out.debounce_repaint = debounce_repaint;
        self.arrive_active = arrive::is_active(ctx);

        let screen_rect = ctx.screen_rect();
        let queue_scroll_y = ctx
            .data(|d| d.get_temp::<f32>(Id::new("bong_queue_drawer_scroll_y")))
            .unwrap_or(0.0);
        let loading_mask = u8::from(input.is_searching)
            | (u8::from(input.home_recs_loading) << 1)
            | (u8::from(input.explore_state.loading_vibe.is_some()) << 2)
            | (u8::from(input.artist_page.is_some_and(|p| p.is_loading)) << 3);
        let scene_dirty = screen_rect != self.last_screen_rect
            || (page_scrolled_y - self.last_page_scroll_y).abs() > 0.1
            || (queue_scroll_y - self.last_queue_scroll_y).abs() > 0.1
            || self.arrive_active
            || self.rail_anim_start.is_some()
            || self.queue_drawer_animating
            || self.now_playing_animating
            || self.backdrop_animating
            || self.bg_drift_active
            || self.tab_changed_this_frame
            || appearance_changed
            || queue_width_changed
            || cover_url != self.last_scene_cover_url
            || self.page_backdrop.builds != self.last_page_bd_builds
            || self.np_backdrop.builds != self.last_np_bd_builds
            || self.queue_drawer_open != self.last_scene_queue_open
            || self.now_playing_open != self.last_scene_np_open
            || self.np_tab != self.last_scene_np_tab
            || input.search_state.request_gen != self.last_scene_search_gen
            || loading_mask != self.last_scene_loading_mask;
        if scene_dirty {
            self.scene_generation = self.scene_generation.wrapping_add(1);
            self.last_screen_rect = screen_rect;
            self.last_page_scroll_y = page_scrolled_y;
            self.last_queue_scroll_y = queue_scroll_y;
            self.last_scene_cover_url = cover_url;
            self.last_page_bd_builds = self.page_backdrop.builds;
            self.last_np_bd_builds = self.np_backdrop.builds;
            self.last_scene_queue_open = self.queue_drawer_open;
            self.last_scene_np_open = self.now_playing_open;
            self.last_scene_np_tab = self.np_tab;
            self.last_scene_search_gen = input.search_state.request_gen;
            self.last_scene_loading_mask = loading_mask;
        }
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
        clear_queue: a.clear_queue || b.clear_queue || c.clear_queue,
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
        close_search_detail: a.close_search_detail || b.close_search_detail || c.close_search_detail,
        close_artist_page: a.close_artist_page || b.close_artist_page || c.close_artist_page,
        reload_page: a.reload_page || b.reload_page || c.reload_page,
        toggle_pause: a.toggle_pause || b.toggle_pause || c.toggle_pause,
        prev: a.prev || b.prev || c.prev,
        next: a.next || b.next || c.next,
    }
}
