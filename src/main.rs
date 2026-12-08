mod app;

use std::path::PathBuf;

use bong::audio::{AudioEngine, read_process_memory_mb};
use bong::db::Db;
use bong::sc_api::ScClient;
use eframe::egui;
use tracing_subscriber::EnvFilter;

fn resolve_db_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong").join("bong.db");
        }
    }
    PathBuf::from("bong.db")
}

fn main() -> eframe::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("bong=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mem_a = read_process_memory_mb();
    tracing::info!(
        "[RAM Checkpoint A] Process start (before Tokio/SQLite/eframe): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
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
            return Ok(());
        }
    };

    let db_path = resolve_db_path();
    let db = match Db::open(&db_path) {
        Ok(db) => db,
        Err(err) => {
            tracing::warn!("Failed to open DB at {}: {err}; falling back to in-memory DB", db_path.display());
            match Db::open_in_memory() {
                Ok(mem) => mem,
                Err(mem_err) => {
                    eprintln!("Failed to initialize SQLite: {mem_err}");
                    return Ok(());
                }
            }
        }
    };

    let sc = match ScClient::new(db.clone()) {
        Ok(sc) => sc,
        Err(err) => {
            eprintln!("Failed to initialize HTTP client: {err}");
            return Ok(());
        }
    };

    let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());

    let mem_b = read_process_memory_mb();
    tracing::info!(
        "[RAM Checkpoint B] After Tokio + SQLite + ScClient init (before eframe::run_native): PrivateWS={:.1} MB (delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (delta={:+.1} MB)",
        mem_b.private_working_set_mb,
        mem_b.private_working_set_mb - mem_a.private_working_set_mb,
        mem_b.working_set_mb,
        mem_b.working_set_mb - mem_a.working_set_mb,
        mem_b.private_commit_mb,
        mem_b.private_commit_mb - mem_a.private_commit_mb
    );

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Bông — Wave 1.4 Studio Auto-Mix")
            .with_inner_size([1040.0, 680.0])
            .with_min_inner_size([760.0, 480.0]),
        vsync: true,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
                eframe::egui_wgpu::WgpuSetupCreateNew {
                    instance_descriptor: eframe::wgpu::InstanceDescriptor {
                        backends: eframe::wgpu::Backends::DX12,
                        flags: eframe::wgpu::InstanceFlags::from_build_config(),
                        backend_options: eframe::wgpu::BackendOptions::default(),
                    },
                    power_preference: eframe::wgpu::PowerPreference::LowPower,
                    native_adapter_selector: None,
                    device_descriptor: std::sync::Arc::new(|_adapter| {
                        eframe::wgpu::DeviceDescriptor {
                            label: Some("egui wgpu device"),
                            required_features: eframe::wgpu::Features::default(),
                            required_limits: eframe::wgpu::Limits {
                                max_texture_dimension_2d: 8192,
                                ..eframe::wgpu::Limits::default()
                            },
                            memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                        }
                    }),
                    trace_path: None,
                },
            ),
            ..Default::default()
        },
        ..Default::default()
    };

    eframe::run_native(
        "Bông",
        native_options,
        Box::new(move |cc| {
            let mem_c_renderer = read_process_memory_mb();
            app::configure_vietnamese_fonts(&cc.egui_ctx);
            let media_controls =
                app::init_media_controls(cc, engine.clone(), cc.egui_ctx.clone());
            let repaint_ctx = cc.egui_ctx.clone();
            engine.set_ui_wakeup(std::sync::Arc::new(move || repaint_ctx.request_repaint()));
            if let Some(render_state) = cc.wgpu_render_state.as_ref() {
                let info = render_state.adapter.get_info();
                tracing::info!(
                    "[GPU Adapter] name={:?}, backend={:?}, device_type={:?}, driver={:?}",
                    info.name,
                    info.backend,
                    info.device_type,
                    info.driver
                );
            } else {
                tracing::warn!("[GPU Adapter] wgpu_render_state is None");
            }
            let mem_c = read_process_memory_mb();
            tracing::info!(
                "[RAM Checkpoint C] Right after eframe window + Wgpu DX12 renderer creation: PrivateWS={:.1} MB (window+DX12 delta={:+.1} MB, font+SMTC delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (total GUI delta={:+.1} MB)",
                mem_c.private_working_set_mb,
                mem_c_renderer.private_working_set_mb - mem_b.private_working_set_mb,
                mem_c.private_working_set_mb - mem_c_renderer.private_working_set_mb,
                mem_c.working_set_mb,
                mem_c.working_set_mb - mem_b.working_set_mb,
                mem_c.private_commit_mb,
                mem_c.private_commit_mb - mem_b.private_commit_mb
            );
            Ok(Box::new(app::BongApp::new(
                rt,
                db,
                sc,
                engine,
                media_controls,
            )))
        }),
    )
}
