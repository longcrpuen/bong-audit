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

struct BongShellApp {
    pending: Option<InitDeps>,
    runtime: Option<ShellRuntime>,
    next_repaint_at: Option<Instant>,
    trimmed_for_idle: bool,
}

impl BongShellApp {
    fn schedule_repaint(&mut self, delay: Duration) {
        let target = Instant::now() + delay;
        self.next_repaint_at = Some(match self.next_repaint_at {
            Some(prev) => prev.min(target),
            None => target,
        });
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
                "[GPU Adapter] name={:?}, vendor=0x{:04X}, device=0x{:04X}, mode=DXGI_GPU_PREFERENCE_MINIMUM_POWER (D3D11_SINGLETHREADED)",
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
        let Some(ref rt) = self.runtime else {
            return;
        };
        match event {
            UserEvent::RequestRepaint => {
                rt.window.request_redraw();
            }
            UserEvent::RequestRepaintAfter(delay) => {
                if delay.is_zero() {
                    rt.window.request_redraw();
                } else {
                    self.schedule_repaint(delay);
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

        let resp = rt.egui_state.on_window_event(&rt.window, &event);
        if resp.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            rt.window.request_redraw();
        }

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                #[cfg(windows)]
                if let Err(err) = rt.renderer.resize(new_size.width, new_size.height) {
                    tracing::warn!("D3D11 resize failed: {err}");
                }
                rt.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                rt.window.request_redraw();
            }
            WindowEvent::Occluded(occluded) => {
                let minimized = rt.window.is_minimized().unwrap_or(false);
                rt.app.set_window_visibility(!occluded, minimized);
                if occluded || minimized {
                    self.next_repaint_at = None;
                } else {
                    rt.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.next_repaint_at = None;
                let size = rt.window.inner_size();
                let minimized = rt.window.is_minimized().unwrap_or(false);
                if minimized || size.width == 0 || size.height == 0 {
                    rt.app.set_window_visibility(false, minimized);
                    return;
                }
                rt.app.set_window_visibility(true, false);
                self.trimmed_for_idle = false;
                let mut raw_input = rt.egui_state.take_egui_input(&rt.window);
                let glide_active = rt.wheel_glide.filter_with_mode(
                    &mut raw_input.events,
                    Instant::now(),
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
                    rt.window.set_minimized(true);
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
                    rt.app.scene_generation(),
                ) {
                    tracing::warn!("D3D11 render failed: {err}");
                }

                if (glide_active && !tab_changed) || rt.app.has_active_animation() {
                    self.schedule_repaint(Duration::from_millis(16));
                } else if let Some(delay) = app_repaint {
                    self.schedule_repaint(delay);
                }
                if let Some(vp) = full_output.viewport_output.get(&egui::ViewportId::ROOT) {
                    if !vp.repaint_delay.is_zero() && vp.repaint_delay < Duration::from_secs(2) {
                        self.schedule_repaint(vp.repaint_delay);
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(ref rt) = self.runtime else {
            return;
        };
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
    };

    if let Err(err) = event_loop.run_app(&mut shell) {
        tracing::error!("winit event loop exited with error: {err}");
    }
}
