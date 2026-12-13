mod app;
#[cfg(windows)]
mod renderer;
mod ui;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bong::audio::{AudioEngine, ProcessMemoryMb, read_process_memory_mb};
use bong::db::Db;
use bong::sc_api::ScClient;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing_subscriber::EnvFilter;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

#[derive(Debug, Clone, Copy)]
enum UserEvent {
    RequestRepaint,
    RequestRepaintAfter(Duration),
}

fn resolve_db_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong").join("bong.db");
        }
    }
    PathBuf::from("bong.db")
}

#[cfg(windows)]
fn apply_win11_dwm_attributes(window: &Window) {
    use core::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut c_void);

    // SAFETY: `hwnd` is a live top-level Win32 window and both attribute values are stack `i32`/`u32`s.
    unsafe {
        let corner_pref = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner_pref).cast(),
            size_of::<i32>() as u32,
        );
        let dark_mode: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_mode).cast(),
            size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_win11_dwm_attributes(_window: &Window) {}

struct InitDeps {
    rt: tokio::runtime::Runtime,
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    mem_b: ProcessMemoryMb,
    proxy: EventLoopProxy<UserEvent>,
}

struct ShellRuntime {
    window: Window,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    wheel_glide: ui::wheel::Glide,
    #[cfg(windows)]
    renderer: renderer::d3d11::D3d11Renderer,
    app: app::BongApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VisibilityTransition {
    Visible,
    BecameHidden,
    StillHidden,
    Restored,
}

pub(crate) fn compute_is_hidden(
    window_occluded: bool,
    is_minimized: bool,
    is_visible: bool,
) -> bool {
    window_occluded || is_minimized || !is_visible
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct VisibilityGate {
    pub window_occluded: bool,
    pub is_hidden: bool,
}

impl VisibilityGate {
    pub fn update(
        &mut self,
        window_occluded: bool,
        is_minimized: bool,
        is_visible: bool,
    ) -> VisibilityTransition {
        self.window_occluded = window_occluded;
        let now_hidden = compute_is_hidden(window_occluded, is_minimized, is_visible);
        let prev = self.is_hidden;
        self.is_hidden = now_hidden;
        match (prev, now_hidden) {
            (false, true) => VisibilityTransition::BecameHidden,
            (true, false) => VisibilityTransition::Restored,
            (true, true) => VisibilityTransition::StillHidden,
            (false, false) => VisibilityTransition::Visible,
        }
    }

    fn sync_window(&mut self, window: &Window) -> VisibilityTransition {
        let minimized = window.is_minimized().unwrap_or(false);
        let visible = window.is_visible().unwrap_or(true);
        self.update(self.window_occluded, minimized, visible)
    }
}

/// Active scroll / hover / transition UI repaint floor (60 FPS).
pub(crate) const ACTIVE_UI_FLOOR: Duration = Duration::from_millis(16);
/// Continuous Kawarp shader / vinyl spin repaint cap (30 FPS).
pub(crate) const SHADER_CAP_FLOOR: Duration = Duration::from_millis(33);

/// Frame-pacing guard mirroring `ytm-rs` `ui/pace.rs`: holds redraws to at least `16ms` (60 FPS)
/// during active UI/scroll transitions, `33ms` (30 FPS) for continuous shaders, and `0 Hz` when idle/hidden.
struct FramePacer {
    last_frame_start: Option<Instant>,
    gap: Option<Duration>,
    gap_checked: Instant,
    override_hz: Option<f64>,
    log_fps: bool,
    window_start: Instant,
    frames: u32,
    worst: Duration,
}

impl FramePacer {
    fn new(now: Instant) -> Self {
        let override_hz = std::env::var("BONG_FPS")
            .or_else(|_| std::env::var("YTM_FPS"))
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|&hz| hz > 1.0);
        let log_fps =
            std::env::var_os("BONG_FPS_LOG").is_some() || std::env::var_os("YTM_FPS_LOG").is_some();
        Self {
            last_frame_start: None,
            gap: Self::compute_gap(None, override_hz),
            gap_checked: now.checked_sub(Duration::from_secs(2)).unwrap_or(now),
            override_hz,
            log_fps,
            window_start: now,
            frames: 0,
            worst: Duration::ZERO,
        }
    }

    fn compute_gap(monitor_hz: Option<f64>, override_hz: Option<f64>) -> Option<Duration> {
        match override_hz {
            Some(hz) if hz > 1.0 => Some(Duration::from_secs_f64(1.0 / hz)),
            _ => Some(
                monitor_hz
                    .filter(|&hz| hz >= 10.0)
                    .map(|hz| Duration::from_secs_f64(0.9 / hz))
                    .unwrap_or(ACTIVE_UI_FLOOR)
                    .max(ACTIVE_UI_FLOOR),
            ),
        }
    }

    fn min_ui_gap(&self) -> Duration {
        self.gap.unwrap_or(ACTIVE_UI_FLOOR)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn clamp_delay(
        &self,
        requested: Duration,
        active_ui: bool,
        shader_only: bool,
        paused_or_hidden: bool,
    ) -> Option<Duration> {
        if paused_or_hidden {
            return None;
        }
        if active_ui {
            Some(requested.max(self.min_ui_gap()))
        } else if shader_only {
            Some(requested.max(SHADER_CAP_FLOOR))
        } else {
            Some(requested.max(self.min_ui_gap()))
        }
    }

    fn refresh_from_window(&mut self, window: &Window, now: Instant) {
        if now.saturating_duration_since(self.gap_checked) >= Duration::from_secs(1) {
            let monitor_hz = window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
                .filter(|&mhz| mhz >= 10_000)
                .map(|mhz| f64::from(mhz) / 1000.0);
            self.gap = Self::compute_gap(monitor_hz, self.override_hz);
            self.gap_checked = now;
        }
    }

    fn remaining_gap(&self, now: Instant) -> Option<Duration> {
        let (last, gap) = (self.last_frame_start?, self.gap?);
        let next = last + gap;
        (next > now).then(|| next - now)
    }

    fn mark_frame_start(&mut self, now: Instant) -> Instant {
        if let Some(prev) = self.last_frame_start {
            self.worst = self.worst.max(now.saturating_duration_since(prev));
        }
        self.last_frame_start = Some(now);
        self.frames += 1;
        let span = now.saturating_duration_since(self.window_start).as_secs_f64();
        if span >= 5.0 {
            if self.log_fps {
                tracing::info!(
                    "fps {:.1}, longest frame {} ms",
                    f64::from(self.frames) / span,
                    self.worst.as_millis()
                );
            }
            self.window_start = now;
            self.frames = 0;
            self.worst = Duration::ZERO;
        }
        now
    }
}

struct BongShellApp {
    pending: Option<InitDeps>,
    runtime: Option<ShellRuntime>,
    next_repaint_at: Option<Instant>,
    trimmed_for_idle: bool,
    vis_gate: VisibilityGate,
    pending_resize: Option<(u32, u32)>,
    force_immediate_redraw: bool,
    pacer: FramePacer,
}

impl BongShellApp {
    fn schedule_repaint_at(&mut self, target: Instant) {
        if self.vis_gate.is_hidden {
            self.next_repaint_at = None;
            return;
        }
        self.next_repaint_at = Some(match self.next_repaint_at {
            Some(prev) => prev.min(target),
            None => target,
        });
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn schedule_repaint(&mut self, delay: Duration) {
        self.schedule_repaint_at(Instant::now() + delay);
    }

    fn schedule_repaint_from(&mut self, began: Instant, delay: Duration) {
        self.schedule_repaint_at(began + delay);
    }

    fn request_paced_redraw(&mut self) {
        if self.vis_gate.is_hidden {
            self.next_repaint_at = None;
            return;
        }
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        let now = Instant::now();
        self.pacer.refresh_from_window(&rt.window, now);
        if let Some(wait) = self.pacer.remaining_gap(now) {
            self.schedule_repaint_at(now + wait);
        } else {
            rt.window.request_redraw();
        }
    }
}

impl ApplicationHandler<UserEvent> for BongShellApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() {
            return;
        }
        let Some(deps) = self.pending.take() else {
            return;
        };

        let attrs = Window::default_attributes()
            .with_title("Bông")
            .with_inner_size(LogicalSize::new(1160.0, 740.0))
            .with_min_inner_size(LogicalSize::new(860.0, 560.0))
            .with_decorations(false)
            .with_visible(false);

        let window = match event_loop.create_window(attrs) {
            Ok(w) => w,
            Err(err) => {
                tracing::error!("Failed to create winit window: {err}");
                event_loop.exit();
                return;
            }
        };

        apply_win11_dwm_attributes(&window);

        #[cfg(windows)]
        let (renderer, adapter_name, mem_c_renderer) = {
            let hwnd_raw = match window.window_handle() {
                Ok(h) => match h.as_raw() {
                    RawWindowHandle::Win32(w32) => w32.hwnd.get(),
                    _ => {
                        tracing::error!("Expected Win32 window handle");
                        event_loop.exit();
                        return;
                    }
                },
                Err(err) => {
                    tracing::error!("Failed to get window handle: {err}");
                    event_loop.exit();
                    return;
                }
            };
            let size = window.inner_size();
            let d3d = match renderer::d3d11::D3d11Renderer::new(hwnd_raw, size.width, size.height)
            {
                Ok(r) => r,
                Err(err) => {
                    tracing::error!("Failed to initialize D3D11 renderer: {err}");
                    event_loop.exit();
                    return;
                }
            };
            let (vid, did) = d3d.adapter_ids();
            let name = d3d.adapter_name().to_string();
            tracing::info!(
                "[GPU Adapter] name={:?}, vendor=0x{:04X}, device=0x{:04X}, mode=DXGI_GPU_PREFERENCE_UNSPECIFIED (D3D11_SINGLETHREADED)",
                name,
                vid,
                did
            );
            (d3d, name, read_process_memory_mb())
        };

        #[cfg(not(windows))]
        let (adapter_name, mem_c_renderer) =
            ("Software".to_string(), read_process_memory_mb());

        let egui_ctx = egui::Context::default();
        let proxy_repaint = deps.proxy.clone();
        egui_ctx.set_request_repaint_callback(move |info| {
            if info.delay.is_zero() {
                let _ = proxy_repaint.send_event(UserEvent::RequestRepaint);
            } else {
                let _ = proxy_repaint.send_event(UserEvent::RequestRepaintAfter(info.delay));
            }
        });

        let proxy_audio = deps.proxy.clone();
        deps.engine.set_ui_wakeup(std::sync::Arc::new(move || {
            let _ = proxy_audio.send_event(UserEvent::RequestRepaint);
        }));

        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(2048),
        );
        egui_state.set_max_texture_side(2048);

        let media_controls =
            app::init_media_controls(&window, deps.engine.clone(), egui_ctx.clone());
        let app = app::BongApp::new_with_config_path(
            deps.rt,
            deps.db,
            deps.sc,
            deps.engine,
            media_controls,
            adapter_name,
            Some(ui::classic::preset::resolve_config_path()),
        );
        app.apply_initial_ui(&egui_ctx);

        let mem_c = read_process_memory_mb();
        tracing::info!(
            "[RAM Checkpoint C] Right after winit + D3D11 renderer creation: PrivateWS={:.1} MB (window+D3D11 delta={:+.1} MB, font+SMTC delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (total GUI delta={:+.1} MB)",
            mem_c.private_working_set_mb,
            mem_c_renderer.private_working_set_mb - deps.mem_b.private_working_set_mb,
            mem_c.private_working_set_mb - mem_c_renderer.private_working_set_mb,
            mem_c.working_set_mb,
            mem_c.working_set_mb - deps.mem_b.working_set_mb,
            mem_c.private_commit_mb,
            mem_c.private_commit_mb - deps.mem_b.private_commit_mb
        );

        window.set_visible(true);
        self.vis_gate = VisibilityGate::default();
        self.force_immediate_redraw = true;
        window.request_redraw();

        self.runtime = Some(ShellRuntime {
            window,
            egui_ctx,
            egui_state,
            wheel_glide: ui::wheel::Glide::default(),
            #[cfg(windows)]
            renderer,
            app,
        });
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        if self.runtime.is_none() {
            return;
        }
        if self.vis_gate.is_hidden {
            self.next_repaint_at = None;
            return;
        }
        match event {
            UserEvent::RequestRepaint => {
                self.request_paced_redraw();
            }
            UserEvent::RequestRepaintAfter(delay) => {
                if delay.is_zero() {
                    self.request_paced_redraw();
                } else {
                    let now = Instant::now();
                    let min_wait = self
                        .runtime
                        .as_ref()
                        .and_then(|rt| {
                            self.pacer.refresh_from_window(&rt.window, now);
                            self.pacer.remaining_gap(now)
                        })
                        .unwrap_or(Duration::ZERO);
                    self.schedule_repaint_at(now + delay.max(min_wait));
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        if rt.window.id() != window_id {
            return;
        }

        if matches!(event, WindowEvent::CloseRequested) {
            event_loop.exit();
            return;
        }
        if let WindowEvent::Occluded(occluded) = event {
            self.vis_gate.window_occluded = occluded;
        }
        if let WindowEvent::Resized(new_size) = event {
            self.pending_resize = Some((new_size.width, new_size.height));
        }

        let transition = self.vis_gate.sync_window(&rt.window);
        let minimized = rt.window.is_minimized().unwrap_or(false);
        let visible = rt.window.is_visible().unwrap_or(true);
        rt.app
            .set_window_visibility(!self.vis_gate.window_occluded && visible, minimized);

        match transition {
            VisibilityTransition::BecameHidden | VisibilityTransition::StillHidden => {
                self.next_repaint_at = None;
                #[cfg(windows)]
                rt.renderer.set_hidden(true);
                return;
            }
            VisibilityTransition::Restored => {
                #[cfg(windows)]
                rt.renderer.set_hidden(false);
                if let Some((w, h)) = self.pending_resize.take() {
                    #[cfg(windows)]
                    if let Err(err) = rt.renderer.resize(w, h) {
                        tracing::warn!("D3D11 resize on restore failed: {err}");
                    }
                }
                self.next_repaint_at = None;
                self.force_immediate_redraw = true;
                rt.window.request_redraw();
                if matches!(event, WindowEvent::Occluded(false)) {
                    return;
                }
            }
            VisibilityTransition::Visible => {}
        }

        let resp = rt.egui_state.on_window_event(&rt.window, &event);
        let mut need_paced_redraw =
            resp.repaint && !matches!(event, WindowEvent::RedrawRequested);

        match event {
            WindowEvent::Resized(_) => {
                if let Some((w, h)) = self.pending_resize.take() {
                    #[cfg(windows)]
                    if let Err(err) = rt.renderer.resize(w, h) {
                        tracing::warn!("D3D11 resize failed: {err}");
                    }
                }
                self.force_immediate_redraw = true;
                need_paced_redraw = false;
                rt.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.force_immediate_redraw = true;
                need_paced_redraw = false;
                rt.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                need_paced_redraw = false;
                self.next_repaint_at = None;
                let size = rt.window.inner_size();
                if self.vis_gate.is_hidden || size.width == 0 || size.height == 0 {
                    return;
                }
                let now = Instant::now();
                self.pacer.refresh_from_window(&rt.window, now);
                if !self.force_immediate_redraw {
                    if let Some(wait) = self.pacer.remaining_gap(now) {
                        self.schedule_repaint_at(now + wait);
                        return;
                    }
                }
                self.force_immediate_redraw = false;
                let frame_start = self.pacer.mark_frame_start(now);

                self.trimmed_for_idle = false;
                let mut raw_input = rt.egui_state.take_egui_input(&rt.window);
                let glide_active = rt.wheel_glide.filter_with_mode(
                    &mut raw_input.events,
                    frame_start,
                    rt.app.smooth_scroll(),
                );
                let is_maximized = rt.window.is_maximized();
                let is_fullscreen = rt.window.fullscreen().is_some();
                rt.app.set_window_fullscreen(is_fullscreen);
                let mut win_actions = ui::WindowActions::default();
                let mut app_repaint: Option<Duration> = None;

                let full_output = rt.egui_ctx.run(raw_input, |ctx| {
                    (win_actions, app_repaint) = rt.app.update(ctx, is_maximized);
                });
                let tab_changed = rt.app.take_tab_changed();
                if tab_changed {
                    rt.wheel_glide.clear();
                }

                rt.egui_state
                    .handle_platform_output(&rt.window, full_output.platform_output);

                if win_actions.close {
                    event_loop.exit();
                    return;
                }
                if win_actions.minimize {
                    #[cfg(windows)]
                    if let Err(err) = rt.renderer.apply_textures_delta(&full_output.textures_delta)
                    {
                        tracing::warn!("D3D11 texture upload before minimize failed: {err}");
                    }
                    rt.window.set_minimized(true);
                    self.vis_gate.update(
                        self.vis_gate.window_occluded,
                        true,
                        rt.window.is_visible().unwrap_or(true),
                    );
                    rt.app.set_window_visibility(false, true);
                    #[cfg(windows)]
                    rt.renderer.set_hidden(true);
                    self.next_repaint_at = None;
                    return;
                }
                if win_actions.toggle_fullscreen {
                    let next_fs = if is_fullscreen {
                        None
                    } else {
                        Some(winit::window::Fullscreen::Borderless(None))
                    };
                    rt.window.set_fullscreen(next_fs);
                }
                if win_actions.toggle_maximize {
                    rt.window.set_maximized(!is_maximized);
                }
                if win_actions.start_drag {
                    let _ = rt.window.drag_window();
                }
                if let Some(dir) = win_actions.start_resize {
                    let _ = rt.window.drag_resize_window(dir);
                }

                let ppp = full_output.pixels_per_point;
                let clipped = rt.egui_ctx.tessellate(full_output.shapes, ppp);
                #[cfg(windows)]
                if let Err(err) = rt.renderer.render(
                    rt.app.clear_rgba(),
                    ppp,
                    &clipped,
                    &full_output.textures_delta,
                ) {
                    tracing::warn!("D3D11 render failed: {err}");
                }

                let active_ui = (glide_active && !tab_changed) || rt.app.has_active_animation();
                let shader_only = !active_ui && rt.app.is_shader_only_animating();
                let ui_floor = self.pacer.min_ui_gap();
                let floor = if shader_only {
                    SHADER_CAP_FLOOR.max(ui_floor)
                } else {
                    ui_floor
                };

                if active_ui {
                    self.schedule_repaint_from(frame_start, ui_floor);
                } else if let Some(delay) = app_repaint {
                    self.schedule_repaint_from(frame_start, delay.max(floor));
                }
                if let Some(vp) = full_output.viewport_output.get(&egui::ViewportId::ROOT) {
                    if !vp.repaint_delay.is_zero() && vp.repaint_delay < Duration::from_secs(2) {
                        self.schedule_repaint_from(frame_start, vp.repaint_delay.max(floor));
                    }
                }
            }
            _ => {}
        }

        if need_paced_redraw {
            self.request_paced_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        let transition = self.vis_gate.sync_window(&rt.window);
        if transition == VisibilityTransition::Restored {
            #[cfg(windows)]
            rt.renderer.set_hidden(false);
            if let Some((w, h)) = self.pending_resize.take() {
                #[cfg(windows)]
                if let Err(err) = rt.renderer.resize(w, h) {
                    tracing::warn!("D3D11 resize on restore failed: {err}");
                }
            }
            self.next_repaint_at = None;
            self.force_immediate_redraw = true;
            rt.window.request_redraw();
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.vis_gate.is_hidden {
            self.next_repaint_at = None;
            #[cfg(windows)]
            rt.renderer.set_hidden(true);
            if !self.trimmed_for_idle {
                #[cfg(windows)]
                rt.renderer.trim();
                self.trimmed_for_idle = true;
            }
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }

        if let Some(deadline) = self.next_repaint_at {
            if Instant::now() >= deadline {
                self.next_repaint_at = None;
                rt.window.request_redraw();
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            // Event-driven 0 Hz idle when paused and not animating.
            if !self.trimmed_for_idle {
                #[cfg(windows)]
                rt.renderer.trim();
                self.trimmed_for_idle = true;
            }
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("bong=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mem_a = read_process_memory_mb();
    tracing::info!(
        "[RAM Checkpoint A] Process start (before Tokio/SQLite/D3D11): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
        mem_a.private_working_set_mb,
        mem_a.working_set_mb,
        mem_a.private_commit_mb
    );

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("Failed to initialize Tokio runtime: {err}");
            return;
        }
    };

    let db_path = resolve_db_path();
    let db = match Db::open(&db_path) {
        Ok(db) => db,
        Err(err) => {
            tracing::warn!(
                "Failed to open DB at {}: {err}; falling back to in-memory DB",
                db_path.display()
            );
            match Db::open_in_memory() {
                Ok(mem) => mem,
                Err(mem_err) => {
                    eprintln!("Failed to initialize SQLite: {mem_err}");
                    return;
                }
            }
        }
    };

    let sc = match ScClient::new(db.clone()) {
        Ok(sc) => sc,
        Err(err) => {
            eprintln!("Failed to initialize HTTP client: {err}");
            return;
        }
    };

    let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());

    let mem_b = read_process_memory_mb();
    tracing::info!(
        "[RAM Checkpoint B] After Tokio + SQLite + ScClient init (before winit/D3D11): PrivateWS={:.1} MB (delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (delta={:+.1} MB)",
        mem_b.private_working_set_mb,
        mem_b.private_working_set_mb - mem_a.private_working_set_mb,
        mem_b.working_set_mb,
        mem_b.working_set_mb - mem_a.working_set_mb,
        mem_b.private_commit_mb,
        mem_b.private_commit_mb - mem_a.private_commit_mb
    );

    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(err) => {
            eprintln!("Failed to build winit EventLoop: {err}");
            return;
        }
    };
    let proxy = event_loop.create_proxy();

    let mut shell = BongShellApp {
        pending: Some(InitDeps {
            rt,
            db,
            sc,
            engine,
            mem_b,
            proxy,
        }),
        runtime: None,
        next_repaint_at: None,
        trimmed_for_idle: false,
        vis_gate: VisibilityGate::default(),
        pending_resize: None,
        force_immediate_redraw: false,
        pacer: FramePacer::new(Instant::now()),
    };

    if let Err(err) = event_loop.run_app(&mut shell) {
        tracing::error!("winit event loop exited with error: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_gate_halts_while_occluded_or_minimized_and_wakes_on_restore() {
        let mut gate = VisibilityGate::default();
        assert!(!gate.is_hidden);
        assert_eq!(gate.update(false, false, true), VisibilityTransition::Visible);

        // Fullscreen game occludes window -> BecameHidden.
        assert_eq!(
            gate.update(true, false, true),
            VisibilityTransition::BecameHidden
        );
        assert!(gate.is_hidden);
        assert_eq!(
            gate.update(true, false, true),
            VisibilityTransition::StillHidden
        );

        // Minimized while occluded stays hidden; un-occluding while still minimized must NOT wake early.
        assert_eq!(
            gate.update(true, true, true),
            VisibilityTransition::StillHidden
        );
        assert_eq!(
            gate.update(false, true, true),
            VisibilityTransition::StillHidden
        );
        assert!(gate.is_hidden);

        // Restoring window transitions true -> false once (`Restored`).
        assert_eq!(
            gate.update(false, false, true),
            VisibilityTransition::Restored
        );
        assert!(!gate.is_hidden);

        // Explicit window hide (`!is_visible`) also halts and wakes on show.
        assert_eq!(
            gate.update(false, false, false),
            VisibilityTransition::BecameHidden
        );
        assert!(gate.is_hidden);
        assert_eq!(
            gate.update(false, false, true),
            VisibilityTransition::Restored
        );

        // Shell repaint timer scheduling is 100% suppressed while hidden.
        let now = Instant::now();
        let mut shell = BongShellApp {
            pending: None,
            runtime: None,
            next_repaint_at: None,
            trimmed_for_idle: false,
            vis_gate: VisibilityGate {
                window_occluded: true,
                is_hidden: true,
            },
            pending_resize: None,
            force_immediate_redraw: false,
            pacer: FramePacer::new(now),
        };
        shell.schedule_repaint(Duration::from_millis(16));
        assert_eq!(
            shell.next_repaint_at, None,
            "hidden window must suppress all timed WaitUntil wakeups"
        );

        assert_eq!(
            shell.vis_gate.update(false, false, true),
            VisibilityTransition::Restored
        );
        shell.schedule_repaint_at(now + Duration::from_millis(500));
        assert_eq!(shell.next_repaint_at, Some(now + Duration::from_millis(500)));
    }

    #[test]
    fn frame_pacer_enforces_60fps_scroll_floor_30fps_shader_cap_and_0fps_idle() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.gap = FramePacer::compute_gap(Some(60.0), None);
        assert_eq!(pacer.gap, Some(ACTIVE_UI_FLOOR));
        assert_eq!(FramePacer::compute_gap(None, None), Some(ACTIVE_UI_FLOOR));
        // High-refresh monitors (144 Hz / 240 Hz) still enforce the 16ms (60 FPS) scroll/UI floor.
        assert_eq!(
            FramePacer::compute_gap(Some(144.0), None),
            Some(ACTIVE_UI_FLOOR)
        );
        assert_eq!(
            FramePacer::compute_gap(Some(240.0), None),
            Some(ACTIVE_UI_FLOOR)
        );
        assert_eq!(
            FramePacer::compute_gap(Some(60.0), Some(100.0)),
            Some(Duration::from_millis(10))
        );

        // First frame runs immediately.
        assert_eq!(pacer.remaining_gap(t0), None);
        pacer.mark_frame_start(t0);

        // 1000 Hz mouse move / 0ms ScrollArea fade 1 ms later -> held back for 15 ms (16ms floor).
        assert_eq!(
            pacer.remaining_gap(t0 + Duration::from_millis(1)),
            Some(Duration::from_millis(15))
        );
        assert_eq!(pacer.remaining_gap(t0 + Duration::from_millis(16)), None);

        // Active scroll/UI floor = 16ms, shader-only cap = 33ms, paused/occluded = None (0 FPS).
        assert_eq!(
            pacer.clamp_delay(Duration::ZERO, true, false, false),
            Some(Duration::from_millis(16))
        );
        assert_eq!(
            pacer.clamp_delay(Duration::from_millis(16), false, true, false),
            Some(Duration::from_millis(33))
        );
        assert_eq!(
            pacer.clamp_delay(Duration::from_millis(16), false, true, true),
            None
        );
    }
}
