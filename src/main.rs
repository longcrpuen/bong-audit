mod app;
mod awake;
mod cache;
#[cfg(windows)]
mod media;
mod occluded;
#[cfg(windows)]
mod renderer;
mod rtss;
mod smtc_identity;
#[cfg_attr(not(windows), allow(dead_code))]
mod tray;
mod trim;
mod ui;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bong::audio::{AudioEngine, ProcessMemoryMb, read_process_memory_mb};
use bong::db::Db;
use bong::sc_api::ScClient;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing_subscriber::EnvFilter;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowId, WindowLevel};

#[derive(Debug, Clone, Copy)]
enum UserEvent {
    RequestRepaint,
    RequestRepaintAfter(Duration),
    SyncMediaState,
    Tray(tray::TrayCmd),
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
fn apply_win11_dwm_attributes(window: &Window, borderless_mini: bool) {
    use core::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE,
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

    // SAFETY: `hwnd` is a live top-level Win32 window and all attribute values are stack `i32`/`u32`s.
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
        let border_color: u32 = if borderless_mini {
            DWMWA_COLOR_NONE
        } else {
            DWMWA_COLOR_DEFAULT
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border_color).cast(),
            size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn apply_win11_dwm_attributes(_window: &Window, _borderless_mini: bool) {}

struct InitDeps {
    rt: tokio::runtime::Runtime,
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    mem_b: ProcessMemoryMb,
    proxy: EventLoopProxy<UserEvent>,
}

const MINI_PLAYER_LOGICAL_W: f64 = ui::classic::mini_player::MINI_PLAYER_W as f64;
const MINI_PLAYER_LOGICAL_H: f64 = ui::classic::mini_player::MINI_PLAYER_H as f64;
const MINI_PLAYER_MARGIN_LOGICAL: f64 = 16.0;
const FULL_WINDOW_DEFAULT_W: f64 = 1160.0;
const FULL_WINDOW_DEFAULT_H: f64 = 740.0;
const FULL_WINDOW_MIN_W: f64 = 860.0;
const FULL_WINDOW_MIN_H: f64 = 560.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct NormalWindowSnapshot {
    outer_pos: (i32, i32),
    inner_size: (u32, u32),
    scale_factor: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct FullWindowGeometry {
    normal_outer_pos: Option<(i32, i32)>,
    normal_inner_size: (u32, u32),
    scale_factor: f64,
    monitor_work_area: WorkAreaRect,
    maximized: bool,
    fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FullWindowRestorePlan {
    normal_pos: (i32, i32),
    normal_size: (u32, u32),
    maximized: bool,
    fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WorkAreaRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl WorkAreaRect {
    fn width(self) -> u32 {
        (self.right - self.left).max(1) as u32
    }

    fn height(self) -> u32 {
        (self.bottom - self.top).max(1) as u32
    }
}

fn scale_physical_size(size: (u32, u32), from_scale: f64, to_scale: f64) -> (u32, u32) {
    let from = from_scale.max(0.5);
    let to = to_scale.max(0.5);
    if (from - to).abs() < 1e-4 {
        return (size.0.max(1), size.1.max(1));
    }
    let ratio = to / from;
    let w = (f64::from(size.0.max(1)) * ratio).round().max(1.0) as u32;
    let h = (f64::from(size.1.max(1)) * ratio).round().max(1.0) as u32;
    (w, h)
}

fn snapshot_full_window_geometry(
    maximized: bool,
    fullscreen: bool,
    live_outer_pos: Option<(i32, i32)>,
    live_inner_size: (u32, u32),
    live_scale: f64,
    monitor_work_area: WorkAreaRect,
    cached_normal: Option<NormalWindowSnapshot>,
) -> FullWindowGeometry {
    let live_scale = live_scale.max(0.5);
    if !maximized && !fullscreen {
        return FullWindowGeometry {
            normal_outer_pos: live_outer_pos,
            normal_inner_size: (live_inner_size.0.max(1), live_inner_size.1.max(1)),
            scale_factor: live_scale,
            monitor_work_area,
            maximized: false,
            fullscreen: false,
        };
    }

    if let Some(normal) = cached_normal {
        return FullWindowGeometry {
            normal_outer_pos: Some(normal.outer_pos),
            normal_inner_size: (normal.inner_size.0.max(1), normal.inner_size.1.max(1)),
            scale_factor: normal.scale_factor.max(0.5),
            monitor_work_area,
            maximized,
            fullscreen,
        };
    }

    let default_w = (FULL_WINDOW_DEFAULT_W * live_scale).round().max(1.0) as u32;
    let default_h = (FULL_WINDOW_DEFAULT_H * live_scale).round().max(1.0) as u32;
    FullWindowGeometry {
        normal_outer_pos: None,
        normal_inner_size: (default_w, default_h),
        scale_factor: live_scale,
        monitor_work_area,
        maximized,
        fullscreen,
    }
}

fn plan_full_window_restore(
    geom: FullWindowGeometry,
    target_work: WorkAreaRect,
    target_scale: f64,
) -> FullWindowRestorePlan {
    let target_scale = target_scale.max(0.5);
    let scaled = scale_physical_size(geom.normal_inner_size, geom.scale_factor, target_scale);
    let min_w = (FULL_WINDOW_MIN_W * target_scale).round().max(1.0) as u32;
    let min_h = (FULL_WINDOW_MIN_H * target_scale).round().max(1.0) as u32;
    let work_w = target_work.width();
    let work_h = target_work.height();
    let clamped_size = (
        scaled.0.max(min_w.min(work_w)).min(work_w),
        scaled.1.max(min_h.min(work_h)).min(work_h),
    );
    let raw_pos = geom.normal_outer_pos.unwrap_or_else(|| {
        let x = target_work.left + ((work_w as i32 - clamped_size.0 as i32) / 2).max(0);
        let y = target_work.top + ((work_h as i32 - clamped_size.1 as i32) / 2).max(0);
        (x, y)
    });
    let normal_pos = clamp_window_pos_to_work_area(raw_pos, clamped_size, target_work);
    FullWindowRestorePlan {
        normal_pos,
        normal_size: clamped_size,
        maximized: geom.maximized,
        fullscreen: geom.fullscreen,
    }
}

const D3D11_RECOVERY_MAX_ATTEMPTS: u32 = 8;
const D3D11_RECOVERY_BASE_MS: u64 = 250;
const D3D11_RECOVERY_MAX_BACKOFF_MS: u64 = 2000;

/// Bounded exponential-backoff scheduler for D3D11 device-loss recovery when playback is Paused
/// (0 FPS idle), preventing a permanently black/frozen window until manual input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct D3d11RecoveryRetry {
    attempts: u32,
    next_retry_at: Option<Instant>,
}

impl D3d11RecoveryRetry {
    fn backoff_for_attempt(attempt_index: u32) -> Duration {
        let shift = attempt_index.min(3);
        let ms = (D3D11_RECOVERY_BASE_MS << shift).min(D3D11_RECOVERY_MAX_BACKOFF_MS);
        Duration::from_millis(ms)
    }

    fn on_failure(&mut self, now: Instant, is_hidden: bool) -> Option<Instant> {
        if is_hidden || self.attempts >= D3D11_RECOVERY_MAX_ATTEMPTS {
            self.next_retry_at = None;
            return None;
        }
        let delay = Self::backoff_for_attempt(self.attempts);
        self.attempts += 1;
        let deadline = now + delay;
        self.next_retry_at = Some(deadline);
        Some(deadline)
    }

    fn on_success(&mut self) {
        self.attempts = 0;
        self.next_retry_at = None;
    }

    fn on_hidden(&mut self) {
        self.next_retry_at = None;
    }

    fn reset_for_manual_wake(&mut self) {
        self.attempts = 0;
        self.next_retry_at = None;
    }

    fn is_exhausted(&self) -> bool {
        self.attempts >= D3D11_RECOVERY_MAX_ATTEMPTS
    }

    fn is_cooling_down(&self, now: Instant) -> bool {
        self.next_retry_at.is_some_and(|deadline| now < deadline)
    }

    fn take_due(&mut self, now: Instant, is_hidden: bool) -> bool {
        if is_hidden {
            self.next_retry_at = None;
            return false;
        }
        if self.next_retry_at.is_some_and(|deadline| now >= deadline) {
            self.next_retry_at = None;
            true
        } else {
            false
        }
    }

    fn next_deadline(&self, is_hidden: bool) -> Option<Instant> {
        if is_hidden { None } else { self.next_retry_at }
    }
}

fn earliest_deadline(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

fn clamp_window_pos_to_work_area(
    pos: (i32, i32),
    win_size: (u32, u32),
    work: WorkAreaRect,
) -> (i32, i32) {
    let max_x = (work.right - win_size.0 as i32).max(work.left);
    let max_y = (work.bottom - win_size.1 as i32).max(work.top);
    (pos.0.clamp(work.left, max_x), pos.1.clamp(work.top, max_y))
}

fn default_mini_player_pos(win_size: (u32, u32), work: WorkAreaRect, margin_px: i32) -> (i32, i32) {
    let raw = (
        work.right - win_size.0 as i32 - margin_px,
        work.bottom - win_size.1 as i32 - margin_px,
    );
    clamp_window_pos_to_work_area(raw, win_size, work)
}

fn resolve_mini_player_pos(
    saved: Option<(i32, i32)>,
    win_size: (u32, u32),
    work: WorkAreaRect,
    margin_px: i32,
) -> (i32, i32) {
    match saved {
        Some(pos) => clamp_window_pos_to_work_area(pos, win_size, work),
        None => default_mini_player_pos(win_size, work, margin_px),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayClickAction {
    Show,
    Hide,
}

fn decide_tray_left_click(
    visible: bool,
    minimized: bool,
    occluded: bool,
    focused: bool,
    focus_just_lost: bool,
) -> TrayClickAction {
    if !visible || minimized || occluded {
        TrayClickAction::Show
    } else if focused || focus_just_lost {
        TrayClickAction::Hide
    } else {
        TrayClickAction::Show
    }
}

#[cfg(windows)]
fn monitor_work_area_for_hwnd(hwnd_raw: isize) -> Option<WorkAreaRect> {
    use core::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };

    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: `MonitorFromWindow` accepts any HWND with `MONITOR_DEFAULTTONEAREST`; `MONITORINFO`
    // has `cbSize` initialized before calling `GetMonitorInfoW`.
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return None;
        }
        Some(WorkAreaRect {
            left: info.rcWork.left,
            top: info.rcWork.top,
            right: info.rcWork.right,
            bottom: info.rcWork.bottom,
        })
    }
}

#[cfg(not(windows))]
fn monitor_work_area_for_hwnd(_hwnd_raw: isize) -> Option<WorkAreaRect> {
    None
}

#[cfg(windows)]
fn monitor_work_area_for_rect(rect: WorkAreaRect) -> Option<WorkAreaRect> {
    use std::mem::size_of;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect,
    };

    let rc = RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    // SAFETY: `MonitorFromRect` with `MONITOR_DEFAULTTONULL` returns null if the saved monitor
    // was disconnected; `MONITORINFO.cbSize` is initialized before calling `GetMonitorInfoW`.
    unsafe {
        let hmon = MonitorFromRect(&rc, MONITOR_DEFAULTTONULL);
        if hmon.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return None;
        }
        Some(WorkAreaRect {
            left: info.rcWork.left,
            top: info.rcWork.top,
            right: info.rcWork.right,
            bottom: info.rcWork.bottom,
        })
    }
}

#[cfg(not(windows))]
fn monitor_work_area_for_rect(_rect: WorkAreaRect) -> Option<WorkAreaRect> {
    None
}

#[cfg(windows)]
fn normal_window_rect_for_hwnd(hwnd_raw: isize) -> Option<((i32, i32), (u32, u32))> {
    use core::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};

    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: `hwnd` is our live top-level Win32 window; struct size fields are initialized.
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut wp).is_err() {
            return None;
        }
        let rc = wp.rcNormalPosition;
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        // `rcNormalPosition` uses workspace coordinates offset by `rcWork - rcMonitor`.
        let (dx, dy) = {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !hmon.is_invalid() && GetMonitorInfoW(hmon, &mut info).as_bool() {
                (
                    info.rcWork.left - info.rcMonitor.left,
                    info.rcWork.top - info.rcMonitor.top,
                )
            } else {
                (0, 0)
            }
        };
        Some(((rc.left + dx, rc.top + dy), (w as u32, h as u32)))
    }
}

#[cfg(not(windows))]
fn normal_window_rect_for_hwnd(_hwnd_raw: isize) -> Option<((i32, i32), (u32, u32))> {
    None
}

#[cfg(windows)]
fn dpi_scale_for_hwnd(hwnd_raw: isize) -> Option<f64> {
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;

    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: `hwnd` is our live top-level Win32 window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    (dpi >= 48).then(|| f64::from(dpi) / 96.0)
}

#[cfg(not(windows))]
fn dpi_scale_for_hwnd(_hwnd_raw: isize) -> Option<f64> {
    None
}

fn find_monitor_matching_work_area(
    window: &Window,
    work: WorkAreaRect,
) -> Option<winit::monitor::MonitorHandle> {
    let cx = work.left + (work.right - work.left) / 2;
    let cy = work.top + (work.bottom - work.top) / 2;
    window.available_monitors().find(|m| {
        let p = m.position();
        let s = m.size();
        cx >= p.x && cx < p.x + s.width as i32 && cy >= p.y && cy < p.y + s.height as i32
    })
}

#[cfg(windows)]
fn restore_and_focus_hwnd(hwnd_raw: isize) {
    use core::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: `hwnd` is our live top-level Win32 window on the UI thread.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn restore_and_focus_hwnd(_hwnd_raw: isize) {}

struct ShellRuntime {
    // Declared before `window` so Win32 subclass detaches (frameless / tray / thumbbar),
    // `D3d11Renderer` SwapChain release, and `BongApp` SMTC worker join complete while `HWND` lives.
    #[cfg(windows)]
    frameless: Option<ui::window_frame::FramelessWindowHandle>,
    #[cfg(windows)]
    tray: Option<tray::TrayHandle>,
    #[cfg(windows)]
    thumbbar: Option<media::thumbbar::ThumbBarHandle>,
    #[cfg(windows)]
    thumbbar_install_failed: bool,
    #[cfg(windows)]
    renderer: Option<renderer::d3d11::D3d11Renderer>,
    app: app::BongApp,
    window: Window,
    #[cfg(windows)]
    hwnd_raw: isize,
    proxy: EventLoopProxy<UserEvent>,
    egui_ctx: egui::Context,
    in_egui_run: Arc<AtomicBool>,
    egui_state: egui_winit::State,
    wheel_glide: ui::wheel::Glide,
    app_start: Instant,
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
    zero_sized: bool,
) -> bool {
    window_occluded || is_minimized || !is_visible || zero_sized
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct VisibilityGate {
    pub window_occluded: bool,
    pub is_minimized: bool,
    pub is_invisible: bool,
    pub zero_sized: bool,
    pub is_hidden: bool,
}

impl VisibilityGate {
    pub fn update(
        &mut self,
        window_occluded: bool,
        is_minimized: bool,
        is_visible: bool,
        zero_sized: bool,
    ) -> VisibilityTransition {
        self.window_occluded = window_occluded;
        self.is_minimized = is_minimized;
        self.is_invisible = !is_visible;
        self.zero_sized = zero_sized;
        let now_hidden = compute_is_hidden(window_occluded, is_minimized, is_visible, zero_sized);
        let prev = self.is_hidden;
        self.is_hidden = now_hidden;
        match (prev, now_hidden) {
            (false, true) => VisibilityTransition::BecameHidden,
            (true, false) => VisibilityTransition::Restored,
            (true, true) => VisibilityTransition::StillHidden,
            (false, false) => VisibilityTransition::Visible,
        }
    }
}

/// Scroll input and inertial glide use native VSync up to 144 Hz and integer division above it.
pub(crate) const SCROLL_TARGET_HZ: f64 = 144.0;
/// UI transitions share the scroll cadence to avoid a rate change when scrolling settles.
pub(crate) const UI_TARGET_HZ: f64 = SCROLL_TARGET_HZ;
/// Active Bento Hero / Focus Disc motion shares the UI cadence.
pub(crate) const DISC_TARGET_HZ: f64 = UI_TARGET_HZ;
/// Active playing seekbar/equalizer refresh target without disc motion (`24 FPS` / 42 ms).
pub(crate) const EQUALIZER_TARGET_HZ: f64 = 24.0;
pub(crate) const EQUALIZER_FRAME_GAP: Duration = Duration::from_millis(42);
/// Continuous Kawarp shader-only animation target (36 FPS / ~27.78 ms exact divisor on 144 Hz,
/// 30 FPS on 120 Hz and 60 Hz).
pub(crate) const SHADER_TARGET_HZ: f64 = 36.0;
/// Idle playback seekbar/time-label refresh rate when no Kawarp shader is active (250 ms gap).
pub(crate) const SEEKBAR_TARGET_HZ: f64 = 4.0;
/// Sub-2ms remaining gaps render directly instead of paying a WaitUntil double-sleep penalty.
const MIN_RESCHEDULE_GAP: Duration = Duration::from_millis(2);

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

/// Scoped RAII guard for Windows `timeBeginPeriod(1)` / `timeEndPeriod(1)` active ONLY while
/// animating (`Scroll` / `Ui` / `Disc`), immediately released when `Paused`, hidden, or dropped.
struct HighResTimer {
    active: bool,
}

impl HighResTimer {
    const fn new() -> Self {
        Self { active: false }
    }

    fn set_active(&mut self, want: bool) {
        if self.active == want {
            return;
        }
        #[cfg(windows)]
        // SAFETY: `timeBeginPeriod(1)` / `timeEndPeriod(1)` are balanced 1:1 via `self.active` and `Drop`.
        unsafe {
            if want {
                let _ = timeBeginPeriod(1);
            } else {
                let _ = timeEndPeriod(1);
            }
        }
        self.active = want;
    }

    #[cfg(test)]
    const fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaceMode {
    /// Wheel input and inertial glide (up to 144 Hz).
    Scroll,
    /// Hover, arrive, scrollbar fade, Now Playing open/close, and click follow-up (up to 144 Hz).
    Ui,
    /// Active Hero and Focus Disc morph and rotation (up to 144 Hz).
    Disc,
    /// Visible playing non-disc wavy seekbar / equalizer (`24 FPS / 42 ms`).
    Equalizer,
    /// Active Kawarp shader-only backdrop animation.
    Shader,
    /// Idle playback without an active Kawarp shader or visible equalizer (seekbar / timer updates only).
    Seekbar,
    /// Paused, idle, or hidden/occluded (0 FPS; event-driven wakeup only).
    Paused,
}

impl PaceMode {
    #[cfg(windows)]
    fn as_str(self) -> &'static str {
        match self {
            Self::Scroll => "Scroll",
            Self::Ui => "Ui",
            Self::Disc => "Disc",
            Self::Equalizer => "Equalizer",
            Self::Shader => "Shader",
            Self::Seekbar => "Seekbar",
            Self::Paused => "Paused",
        }
    }
}

#[inline]
const fn needs_high_res_timer(mode: PaceMode, is_hidden: bool) -> bool {
    !is_hidden && matches!(mode, PaceMode::Scroll | PaceMode::Ui | PaceMode::Disc)
}

fn select_pace_mode(
    scroll_active: bool,
    active_ui: bool,
    disc_active: bool,
    equalizer_active: bool,
    playing_or_ambient: bool,
    had_kawarp: bool,
    window_focused: bool,
) -> PaceMode {
    if scroll_active {
        PaceMode::Scroll
    } else if active_ui {
        PaceMode::Ui
    } else if disc_active && window_focused {
        PaceMode::Disc
    } else if playing_or_ambient && had_kawarp && window_focused {
        PaceMode::Shader
    } else if equalizer_active && window_focused {
        PaceMode::Equalizer
    } else if playing_or_ambient {
        PaceMode::Seekbar
    } else {
        PaceMode::Paused
    }
}

/// Wakeup classification for direct user input events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirectInputKind {
    /// Discrete transition (click, key, IME, resize, focus, DPI change, touch start/end):
    /// always wakes immediately (0 ms delay).
    Discrete,
    /// Pointer or window motion: wakes immediately from Seekbar/Shader/Paused, paced at Ui thereafter.
    Move,
    /// Wheel scroll: promotes to Scroll; wakes immediately from Seekbar/Shader/Paused, paced at Scroll thereafter.
    Wheel,
}

impl DirectInputKind {
    fn from_window_event(event: &WindowEvent) -> Option<Self> {
        match event {
            WindowEvent::MouseInput { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Resized(_)
            | WindowEvent::Focused(_)
            | WindowEvent::ScaleFactorChanged { .. } => Some(Self::Discrete),
            WindowEvent::Touch(touch) => match touch.phase {
                winit::event::TouchPhase::Started
                | winit::event::TouchPhase::Ended
                | winit::event::TouchPhase::Cancelled => Some(Self::Discrete),
                winit::event::TouchPhase::Moved => Some(Self::Move),
            },
            WindowEvent::CursorMoved { .. } | WindowEvent::Moved(_) => Some(Self::Move),
            WindowEvent::MouseWheel { .. } => Some(Self::Wheel),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputRedraw {
    /// Bypass any remaining Seekbar/Shader/Ui gap and render immediately.
    Immediate,
    /// Pace at the promoted mode (`Ui` <= 72 Hz or `Scroll` at native VSync).
    Paced,
}

/// Frame-pacing guard mirroring `ytm-rs` `ui/pace.rs`: native VSync while scrolling, an integer
/// VSync divisor for UI animation / shader-only frames, and `0 Hz` when idle/hidden.
struct FramePacer {
    last_frame_start: Option<Instant>,
    monitor_hz: f64,
    mode: PaceMode,
    input_driven_frame: bool,
    pending_input_frame: bool,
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
            monitor_hz: override_hz.unwrap_or(60.0),
            mode: PaceMode::Ui,
            input_driven_frame: false,
            pending_input_frame: false,
            gap_checked: now.checked_sub(Duration::from_secs(2)).unwrap_or(now),
            override_hz,
            log_fps,
            window_start: now,
            frames: 0,
            worst: Duration::ZERO,
        }
    }

    /// Smallest integer divisor `d` of `monitor_hz` with `monitor_hz / d <= max_hz`.
    fn divisor(monitor_hz: f64, max_hz: f64) -> f64 {
        (monitor_hz / max_hz - 1e-6).ceil().max(1.0)
    }

    /// Effective frame rate for `mode` on a `monitor_hz` display.
    fn fps(monitor_hz: f64, mode: PaceMode) -> f64 {
        match mode {
            PaceMode::Scroll => monitor_hz / Self::divisor(monitor_hz, SCROLL_TARGET_HZ),
            PaceMode::Ui => monitor_hz / Self::divisor(monitor_hz, UI_TARGET_HZ),
            PaceMode::Disc => monitor_hz / Self::divisor(monitor_hz, DISC_TARGET_HZ),
            PaceMode::Equalizer => EQUALIZER_TARGET_HZ,
            PaceMode::Shader => monitor_hz / Self::divisor(monitor_hz, SHADER_TARGET_HZ),
            PaceMode::Seekbar => SEEKBAR_TARGET_HZ,
            PaceMode::Paused => 0.0,
        }
    }

    /// Gap between frame starts: 0.9x VSync slack only when running 1:1 with monitor VSync (where
    /// `Present(1, 0)` holds the real cadence); exact period for integer-divisor / equalizer / seekbar
    /// modes and the `BONG_FPS` dev override so the pacer never overshoots by +11.1%.
    fn gap_for(&self, mode: PaceMode) -> Duration {
        if mode == PaceMode::Equalizer {
            return EQUALIZER_FRAME_GAP;
        }
        let fps = Self::fps(self.monitor_hz, mode);
        if fps <= 0.0 {
            return self.gap_for(PaceMode::Ui);
        }
        let vsync_1_to_1 = self.override_hz.is_none() && fps >= self.monitor_hz - 1e-6;
        let slack = if vsync_1_to_1 { 0.9 } else { 1.0 };
        Duration::from_secs_f64(slack / fps)
    }

    /// Input-driven redraw gate: honors the active pace mode (Scroll / Ui / Shader / Seekbar / Paused).
    fn min_ui_gap(&self) -> Duration {
        self.gap_for(self.mode)
    }

    fn refresh_from_window(&mut self, window: &Window, now: Instant) {
        if self.override_hz.is_none()
            && now.saturating_duration_since(self.gap_checked) >= Duration::from_secs(1)
        {
            self.monitor_hz = window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
                .filter(|&mhz| mhz >= 10_000)
                .map_or(60.0, |mhz| f64::from(mhz) / 1000.0);
            self.gap_checked = now;
        }
    }

    fn remaining_gap(&self, now: Instant) -> Option<Duration> {
        let next = self.last_frame_start? + self.min_ui_gap();
        (next > now).then(|| next - now)
    }

    /// Promote pace mode on direct user input and decide whether to bypass the remaining gap.
    fn on_direct_input(&mut self, kind: DirectInputKind, now: Instant) -> InputRedraw {
        let was_low_rate = matches!(
            self.mode,
            PaceMode::Equalizer | PaceMode::Seekbar | PaceMode::Shader | PaceMode::Paused
        );
        self.mode = match kind {
            DirectInputKind::Wheel => PaceMode::Scroll,
            DirectInputKind::Discrete => {
                if self.mode == PaceMode::Scroll {
                    PaceMode::Scroll
                } else {
                    PaceMode::Ui
                }
            }
            DirectInputKind::Move => {
                if matches!(self.mode, PaceMode::Scroll | PaceMode::Ui | PaceMode::Disc) {
                    self.mode
                } else {
                    PaceMode::Ui
                }
            }
        };
        if kind == DirectInputKind::Move {
            return InputRedraw::Paced;
        }
        self.pending_input_frame = true;

        let wake_from_idle = was_low_rate && !self.input_driven_frame;
        if kind == DirectInputKind::Discrete
            || wake_from_idle
            || self.remaining_gap(now).is_none()
        {
            InputRedraw::Immediate
        } else {
            InputRedraw::Paced
        }
    }

    fn mark_frame_start(&mut self, now: Instant) -> Instant {
        self.input_driven_frame = std::mem::take(&mut self.pending_input_frame);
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
    hidden_flag: Arc<AtomicBool>,
    winit_occluded: bool,
    occlusion_watcher: occluded::Watcher,
    ws_trimmer: trim::Trimmer,
    awake: Arc<Mutex<Option<awake::Awake>>>,
    window_focused: bool,
    last_focus_lost_at: Option<Instant>,
    pending_pointer_reset: bool,
    mini_player: bool,
    full_window_geom: Option<FullWindowGeometry>,
    last_normal_geom: Option<NormalWindowSnapshot>,
    pending_resize: Option<(u32, u32)>,
    force_immediate_redraw: bool,
    pacer: FramePacer,
    high_res_timer: HighResTimer,
    d3d11_retry: D3d11RecoveryRetry,
}

fn reset_pointer_input(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    // egui 0.31 leaves buttons held on PointerGone so drags can continue outside the viewport.
    ctx.input_mut(|input| {
        input.pointer = egui::PointerState::default();
        input.modifiers = egui::Modifiers::NONE;
    });
    raw_input.modifiers = egui::Modifiers::NONE;
    raw_input.events.insert(0, egui::Event::PointerGone);
}

fn dispatch_audio_ui_wakeup(hidden: &AtomicBool, send_repaint: impl FnOnce()) -> bool {
    if hidden.load(Ordering::Acquire) {
        false
    } else {
        send_repaint();
        true
    }
}

fn compute_wait_deadline(
    is_hidden: bool,
    next_repaint_at: Option<Instant>,
    occlusion_deadline: Option<Instant>,
    trim_deadline: Option<Instant>,
) -> Option<Instant> {
    let mut earliest = if is_hidden { None } else { next_repaint_at };
    for d in [occlusion_deadline, trim_deadline].into_iter().flatten() {
        earliest = Some(match earliest {
            Some(prev) => prev.min(d),
            None => d,
        });
    }
    earliest
}

impl BongShellApp {
    fn sync_awake(&mut self) {
        let Some(ref rt) = self.runtime else {
            return;
        };
        let playing = rt.app.is_playing_live();
        if let Ok(mut guard) = self.awake.lock() {
            if let Some(ref mut awake) = *guard {
                awake.set(awake::Keep::of(playing));
            }
        }
    }

    #[cfg(windows)]
    fn install_thumbbar_for(
        hwnd_raw: isize,
        initial_playing: bool,
        engine: AudioEngine,
        egui_ctx: egui::Context,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Option<media::thumbbar::ThumbBarHandle> {
        let on_event: Arc<dyn Fn(souvlaki::MediaControlEvent) + Send + Sync> =
            Arc::new(move |ev| {
                app::dispatch_media_control_event(&engine, &egui_ctx, ev);
            });
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = proxy.send_event(UserEvent::SyncMediaState);
        });
        media::thumbbar::ThumbBarHandle::install(
            hwnd_raw as *mut core::ffi::c_void,
            initial_playing,
            on_event,
            wake,
        )
    }

    #[cfg(windows)]
    fn sync_thumbbar(&mut self) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        let enabled = rt.app.taskbar_thumbbar_enabled();
        let playing = rt.app.is_playing_live();
        if enabled && rt.thumbbar.is_none() && !rt.thumbbar_install_failed {
            rt.thumbbar = Self::install_thumbbar_for(
                rt.hwnd_raw,
                playing,
                rt.app.audio_engine(),
                rt.egui_ctx.clone(),
                rt.proxy.clone(),
            );
            if rt.thumbbar.is_none() {
                rt.thumbbar_install_failed = true;
            }
        }
        if let Some(ref tb) = rt.thumbbar {
            tb.set_visible(enabled);
            tb.set_playing(playing);
        }
    }

    #[cfg(not(windows))]
    fn sync_thumbbar(&mut self) {}

    #[cfg(windows)]
    fn sync_tray(&mut self) {
        let Some(ref rt) = self.runtime else {
            return;
        };
        if let Some(ref tray) = rt.tray {
            let visible =
                rt.window.is_visible().unwrap_or(true) && !rt.window.is_minimized().unwrap_or(false);
            tray.update(rt.app.tray_state(visible));
        }
    }

    #[cfg(not(windows))]
    fn sync_tray(&mut self) {}

    fn current_work_area(&self) -> WorkAreaRect {
        let fallback_from_winit = self.runtime.as_ref().and_then(|rt| {
            rt.window.current_monitor().map(|m| {
                let p = m.position();
                let s = m.size();
                WorkAreaRect {
                    left: p.x,
                    top: p.y,
                    right: p.x + s.width as i32,
                    bottom: p.y + s.height as i32,
                }
            })
        });
        #[cfg(windows)]
        let hwnd_work = self
            .runtime
            .as_ref()
            .and_then(|rt| monitor_work_area_for_hwnd(rt.hwnd_raw));
        #[cfg(not(windows))]
        let hwnd_work = None;

        hwnd_work.or(fallback_from_winit).unwrap_or(WorkAreaRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        })
    }

    fn hide_to_tray(&mut self, textures_delta: Option<&egui::TexturesDelta>) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        #[cfg(windows)]
        if let Some(delta) = textures_delta {
            if !delta.is_empty() {
                if let Some(ref mut renderer) = rt.renderer {
                    if let Err(err) = renderer.apply_textures_delta(delta) {
                        tracing::warn!("D3D11 texture upload before hide-to-tray failed: {err}");
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = textures_delta;

        rt.window.set_visible(false);
        self.window_focused = false;
        self.winit_occluded = false;
        self.occlusion_watcher.clear_on_wake();
        self.vis_gate.update(
            false,
            rt.window.is_minimized().unwrap_or(false),
            false,
            self.vis_gate.zero_sized,
        );
        self.hidden_flag
            .store(self.vis_gate.is_hidden, Ordering::Release);
        rt.app.set_window_visibility(false, true);
        self.sync_awake();
        self.enter_hidden(true);
        self.sync_tray();
    }

    fn show_from_tray(&mut self) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        if rt.window.is_minimized().unwrap_or(false) {
            rt.window.set_minimized(false);
        }
        rt.window.set_visible(true);
        #[cfg(windows)]
        restore_and_focus_hwnd(rt.hwnd_raw);
        rt.window.focus_window();
        apply_win11_dwm_attributes(&rt.window, self.mini_player);
        if self.mini_player {
            rt.window.set_window_level(WindowLevel::AlwaysOnTop);
        }
        self.window_focused = true;
        self.last_focus_lost_at = None;
        self.winit_occluded = false;
        self.occlusion_watcher.clear_on_wake();
        let size = rt.window.inner_size();
        self.vis_gate
            .update(false, false, true, size.width == 0 || size.height == 0);
        self.hidden_flag
            .store(self.vis_gate.is_hidden, Ordering::Release);
        rt.app.set_window_visibility(true, false);
        self.exit_hidden();
        self.sync_tray();
    }

    fn record_normal_window_geometry(&mut self) {
        if self.mini_player {
            return;
        }
        let Some(ref rt) = self.runtime else {
            return;
        };
        if rt.window.is_maximized()
            || rt.window.fullscreen().is_some()
            || rt.window.is_minimized().unwrap_or(false)
        {
            return;
        }
        let inner = rt.window.inner_size();
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let Ok(outer) = rt.window.outer_position() else {
            return;
        };
        #[cfg(windows)]
        let scale = dpi_scale_for_hwnd(rt.hwnd_raw).unwrap_or_else(|| rt.window.scale_factor());
        #[cfg(not(windows))]
        let scale = rt.window.scale_factor();
        self.last_normal_geom = Some(NormalWindowSnapshot {
            outer_pos: (outer.x, outer.y),
            inner_size: (inner.width, inner.height),
            scale_factor: scale.max(0.5),
        });
    }

    fn enter_mini_player(&mut self) {
        if self.mini_player {
            return;
        }
        let work = self.current_work_area();
        let Some(ref mut rt) = self.runtime else {
            return;
        };

        let maximized = rt.window.is_maximized();
        let fullscreen = rt.window.fullscreen().is_some();
        let inner = rt.window.inner_size();
        let live_outer_pos = (!maximized && !fullscreen)
            .then(|| rt.window.outer_position().ok())
            .flatten()
            .map(|p| (p.x, p.y));
        #[cfg(windows)]
        let live_scale =
            dpi_scale_for_hwnd(rt.hwnd_raw).unwrap_or_else(|| rt.window.scale_factor());
        #[cfg(not(windows))]
        let live_scale = rt.window.scale_factor();
        #[cfg(windows)]
        let cached_normal = self.last_normal_geom.or_else(|| {
            (maximized || fullscreen)
                .then(|| normal_window_rect_for_hwnd(rt.hwnd_raw))
                .flatten()
                .map(|(outer_pos, inner_size)| NormalWindowSnapshot {
                    outer_pos,
                    inner_size,
                    scale_factor: live_scale.max(0.5),
                })
        });
        #[cfg(not(windows))]
        let cached_normal = self.last_normal_geom;

        self.full_window_geom = Some(snapshot_full_window_geometry(
            maximized,
            fullscreen,
            live_outer_pos,
            (inner.width.max(1), inner.height.max(1)),
            live_scale,
            work,
            cached_normal,
        ));

        #[cfg(windows)]
        if let Some(ref frameless) = rt.frameless {
            frameless.set_state(true, false);
        }

        if fullscreen {
            rt.window.set_fullscreen(None);
            rt.app.set_window_fullscreen(false);
        }
        if maximized {
            rt.window.set_maximized(false);
        }

        let scale = live_scale.max(0.5);
        let mini_logical = LogicalSize::new(MINI_PLAYER_LOGICAL_W, MINI_PLAYER_LOGICAL_H);
        let mini_phys: PhysicalSize<u32> = mini_logical.to_physical(scale);
        let margin_px = (MINI_PLAYER_MARGIN_LOGICAL * scale).round() as i32;
        let pos = resolve_mini_player_pos(
            rt.app.mini_player_pos(),
            (mini_phys.width.max(1), mini_phys.height.max(1)),
            work,
            margin_px,
        );

        rt.window.set_min_inner_size(Some(mini_logical));
        rt.window.set_resizable(false);
        rt.window.set_window_level(WindowLevel::AlwaysOnTop);
        let _ = rt.window.request_inner_size(mini_logical);
        rt.window
            .set_outer_position(PhysicalPosition::new(pos.0, pos.1));
        apply_win11_dwm_attributes(&rt.window, true);

        self.mini_player = true;
        rt.app.set_mini_player(true, &rt.egui_ctx);
        self.force_immediate_redraw = true;
        rt.window.request_redraw();
        self.sync_tray();
    }

    fn save_mini_player_pos(&mut self) {
        if !self.mini_player {
            return;
        }
        let work = self.current_work_area();
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        let minimized = rt.window.is_minimized().unwrap_or(false);
        let outer_size = rt.window.outer_size();
        if !should_persist_mini_player_pos(minimized, (outer_size.width, outer_size.height)) {
            return;
        }
        if let Ok(pos) = rt.window.outer_position() {
            let clamped = clamp_window_pos_to_work_area(
                (pos.x, pos.y),
                (outer_size.width, outer_size.height),
                work,
            );
            rt.app.set_mini_player_pos(Some(clamped));
        }
    }

    fn exit_mini_player(&mut self) {
        if !self.mini_player {
            return;
        }
        self.save_mini_player_pos();
        let fallback_work = self.current_work_area();
        let Some(ref mut rt) = self.runtime else {
            return;
        };

        rt.window.set_window_level(WindowLevel::Normal);
        rt.window.set_resizable(true);
        rt.window
            .set_min_inner_size(Some(LogicalSize::new(FULL_WINDOW_MIN_W, FULL_WINDOW_MIN_H)));

        let geom = self.full_window_geom.take().unwrap_or_else(|| {
            #[cfg(windows)]
            let scale =
                dpi_scale_for_hwnd(rt.hwnd_raw).unwrap_or_else(|| rt.window.scale_factor()).max(0.5);
            #[cfg(not(windows))]
            let scale = rt.window.scale_factor().max(0.5);
            let default_phys: PhysicalSize<u32> =
                LogicalSize::new(FULL_WINDOW_DEFAULT_W, FULL_WINDOW_DEFAULT_H).to_physical(scale);
            FullWindowGeometry {
                normal_outer_pos: None,
                normal_inner_size: (default_phys.width, default_phys.height),
                scale_factor: scale,
                monitor_work_area: fallback_work,
                maximized: false,
                fullscreen: false,
            }
        });

        #[cfg(windows)]
        if let Some(ref frameless) = rt.frameless {
            frameless.set_state(false, geom.fullscreen);
        }

        // Return to the saved monitor if still connected; only fall back to the Mini Player's
        // current monitor when the previous monitor was disconnected.
        let target_work =
            monitor_work_area_for_rect(geom.monitor_work_area).unwrap_or(fallback_work);

        // Move to the target monitor FIRST so Windows switches the window's DPI before sizing.
        let initial_plan = plan_full_window_restore(geom, target_work, geom.scale_factor);
        rt.window.set_outer_position(PhysicalPosition::new(
            initial_plan.normal_pos.0,
            initial_plan.normal_pos.1,
        ));

        #[cfg(windows)]
        let target_scale =
            dpi_scale_for_hwnd(rt.hwnd_raw).unwrap_or_else(|| rt.window.scale_factor()).max(0.5);
        #[cfg(not(windows))]
        let target_scale = rt.window.scale_factor().max(0.5);

        let plan = plan_full_window_restore(geom, target_work, target_scale);
        let _ = rt.window.request_inner_size(PhysicalSize::new(
            plan.normal_size.0.max(1),
            plan.normal_size.1.max(1),
        ));
        rt.window
            .set_outer_position(PhysicalPosition::new(plan.normal_pos.0, plan.normal_pos.1));
        self.last_normal_geom = Some(NormalWindowSnapshot {
            outer_pos: plan.normal_pos,
            inner_size: plan.normal_size,
            scale_factor: target_scale,
        });

        if plan.maximized {
            rt.window.set_maximized(true);
        }
        if plan.fullscreen {
            let target_mon = find_monitor_matching_work_area(&rt.window, target_work);
            rt.window
                .set_fullscreen(Some(winit::window::Fullscreen::Borderless(target_mon)));
            rt.app.set_window_fullscreen(true);
        }
        apply_win11_dwm_attributes(&rt.window, false);

        self.mini_player = false;
        rt.app.set_mini_player(false, &rt.egui_ctx);
        self.force_immediate_redraw = true;
        rt.window.request_redraw();
        self.sync_tray();
    }

    fn toggle_mini_player(&mut self) {
        if self.mini_player {
            self.exit_mini_player();
        } else {
            self.enter_mini_player();
        }
    }

    fn handle_close_request(
        &mut self,
        event_loop: &ActiveEventLoop,
        textures_delta: Option<&egui::TexturesDelta>,
    ) {
        let configured = self
            .runtime
            .as_ref()
            .map_or(bong::config::CloseAction::Exit, |rt| rt.app.close_action());
        match effective_close_action(self.mini_player, configured) {
            bong::config::CloseAction::MinimizeToTray => self.hide_to_tray(textures_delta),
            bong::config::CloseAction::SwitchToMiniPlayer => {
                #[cfg(windows)]
                if let (Some(delta), Some(rt)) = (textures_delta, self.runtime.as_mut()) {
                    if !delta.is_empty() {
                        if let Some(ref mut renderer) = rt.renderer {
                            if let Err(err) = renderer.apply_textures_delta(delta) {
                                tracing::warn!(
                                    "D3D11 texture upload before switch-to-mini failed: {err}"
                                );
                            }
                        }
                    }
                }
                #[cfg(not(windows))]
                let _ = textures_delta;
                self.enter_mini_player();
            }
            bong::config::CloseAction::Exit => self.quit_app(event_loop),
        }
    }

    fn quit_app(&mut self, event_loop: &ActiveEventLoop) {
        self.save_mini_player_pos();
        if let Some(ref mut rt) = self.runtime {
            rt.app.save_config();
            rt.app.shutdown_audio();
        }
        self.runtime = None;
        self.release_awake();
        event_loop.exit();
    }

    fn release_awake(&mut self) {
        if let Ok(mut guard) = self.awake.lock() {
            guard.take();
        }
    }

    fn sync_visibility_and_trim(
        &mut self,
        now: Instant,
        size_override: Option<(u32, u32)>,
    ) -> Option<VisibilityTransition> {
        let rt = self.runtime.as_mut()?;
        let size = size_override.unwrap_or_else(|| {
            let s = rt.window.inner_size();
            (s.width, s.height)
        });
        let minimized = rt.window.is_minimized().unwrap_or(false);
        let visible = rt.window.is_visible().unwrap_or(true);
        let zero_sized = size.0 == 0 || size.1 == 0;
        let should_poll_occlusion = !self.window_focused && !minimized && visible && !zero_sized;
        #[cfg(windows)]
        let hwnd_raw = rt.hwnd_raw;
        #[cfg(not(windows))]
        let hwnd_raw = 0isize;
        let os_occluded = self
            .occlusion_watcher
            .sync(should_poll_occlusion, now, || occluded::is_hwnd_occluded(hwnd_raw));
        let combined_occluded = self.winit_occluded || os_occluded;
        let transition = self
            .vis_gate
            .update(combined_occluded, minimized, visible, zero_sized);
        self.hidden_flag
            .store(self.vis_gate.is_hidden, Ordering::Release);
        rt.app
            .set_window_visibility(!combined_occluded && visible, minimized || zero_sized);
        let is_hidden = self.vis_gate.is_hidden;
        self.ws_trimmer.update_with(is_hidden, now, || {
            #[cfg(windows)]
            if let Some(ref mut renderer) = rt.renderer {
                renderer.flush_and_trim();
            }
            trim::working_set();
        });
        Some(transition)
    }

    fn enter_hidden(&mut self, force_trim: bool) {
        self.hidden_flag.store(true, Ordering::Release);
        self.next_repaint_at = None;
        self.d3d11_retry.on_hidden();
        self.force_immediate_redraw = false;
        self.pacer.mode = PaceMode::Paused;
        self.pacer.pending_input_frame = false;
        self.pacer.input_driven_frame = false;
        self.high_res_timer.set_active(false);
        if let Some(ref mut rt) = self.runtime {
            rt.app.audio_engine().set_window_hidden(true);
            let should_trim = force_trim || !self.trimmed_for_idle;
            if should_trim {
                rt.app.evict_non_pinned_artwork();
                ui::classic::vector::release_icon_atlas(&rt.egui_ctx);
                rt.app.trim_for_minimize();
                let delta = rt.egui_ctx.tex_manager().write().take_delta();
                #[cfg(windows)]
                if !delta.is_empty() {
                    if let Some(ref mut renderer) = rt.renderer {
                        if let Err(err) = renderer.apply_textures_delta(&delta) {
                            tracing::warn!("D3D11 texture delta flush on hide failed: {err}");
                        }
                    }
                }
                #[cfg(not(windows))]
                let _ = delta;
            }
            #[cfg(windows)]
            if let Some(ref mut renderer) = rt.renderer {
                let was_hidden = renderer.is_hidden();
                renderer.set_hidden(true);
                if should_trim && was_hidden {
                    renderer.flush_and_trim();
                }
            }
            if should_trim {
                self.trimmed_for_idle = true;
            }
        }
        if self.vis_gate.is_minimized || self.vis_gate.is_invisible {
            self.ws_trimmer.trim_now(Instant::now());
        }
        self.sync_tray();
    }

    #[cfg(windows)]
    fn recover_d3d11_device(&mut self) {
        let Some(ref mut rt) = self.runtime else {
            return;
        };
        // Drop the dead swapchain/device FIRST so DXGI Flip Model allows a fresh swapchain on `hwnd_raw`.
        rt.renderer = None;
        let size = rt.window.inner_size();
        if size.width == 0 || size.height == 0 {
            self.d3d11_retry.on_hidden();
            return;
        }
        match renderer::d3d11::D3d11Renderer::new(rt.hwnd_raw, size.width, size.height) {
            Ok(fresh) => {
                tracing::info!(
                    "D3D11 device recovered cleanly on '{}' ({}x{})",
                    fresh.adapter_name(),
                    size.width,
                    size.height
                );
                self.d3d11_retry.on_success();
                rt.renderer = Some(fresh);
                rt.app.on_gpu_device_reset(&rt.egui_ctx);
                self.force_immediate_redraw = true;
                rt.window.request_redraw();
            }
            Err(err) => {
                let now = Instant::now();
                if let Some(deadline) = self.d3d11_retry.on_failure(now, self.vis_gate.is_hidden) {
                    tracing::warn!(
                        "D3D11 device recovery failed (attempt {}/{}, retrying in {} ms): {err}",
                        self.d3d11_retry.attempts,
                        D3D11_RECOVERY_MAX_ATTEMPTS,
                        deadline.saturating_duration_since(now).as_millis()
                    );
                } else {
                    tracing::warn!(
                        "D3D11 device recovery failed (retries exhausted or hidden; will retry on restore/input): {err}"
                    );
                }
            }
        }
    }

    fn exit_hidden(&mut self) {
        self.hidden_flag.store(false, Ordering::Release);
        self.ws_trimmer.reset();
        self.d3d11_retry.reset_for_manual_wake();
        #[cfg(windows)]
        let mut device_lost = false;
        if let Some(ref mut rt) = self.runtime {
            rt.app.audio_engine().set_window_hidden(false);
            let target_size = self.pending_resize.take().or_else(|| {
                let s = rt.window.inner_size();
                (s.width > 0 && s.height > 0).then_some((s.width, s.height))
            });
            #[cfg(windows)]
            {
                if let Some(ref mut renderer) = rt.renderer {
                    if let Some((w, h)) = target_size {
                        if let Err(err) = renderer.resize(w, h) {
                            tracing::warn!("D3D11 resize on restore failed: {err}");
                            if err.is_device_lost() {
                                device_lost = true;
                            }
                        }
                    }
                    if !device_lost {
                        renderer.set_hidden(false);
                    }
                } else {
                    device_lost = true;
                }
            }
            #[cfg(not(windows))]
            let _ = target_size;
            self.next_repaint_at = None;
            self.force_immediate_redraw = true;
            rt.window.request_redraw();
        }
        #[cfg(windows)]
        if device_lost {
            self.recover_d3d11_device();
        }
        self.sync_awake();
        self.sync_thumbbar();
        self.sync_tray();
    }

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

    /// Cancel any stale Seekbar/Shader sleep deadline and apply direct user input pacing.
    /// Returns `true` when an immediate (0 ms) redraw is required.
    fn apply_direct_input(
        pacer: &mut FramePacer,
        next_repaint_at: &mut Option<Instant>,
        force_immediate_redraw: &mut bool,
        kind: DirectInputKind,
        now: Instant,
    ) -> bool {
        *next_repaint_at = None;
        match pacer.on_direct_input(kind, now) {
            InputRedraw::Immediate => {
                *force_immediate_redraw = true;
                true
            }
            InputRedraw::Paced => false,
        }
    }

    fn request_paced_redraw(&mut self) {
        if self.vis_gate.is_hidden {
            self.next_repaint_at = None;
            self.force_immediate_redraw = false;
            return;
        }
        if self.force_immediate_redraw {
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

        let win_icon = Icon::from_rgba(smtc_identity::render_app_icon_rgba(32), 32, 32).ok();
        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes()
            .with_title("Bông")
            .with_inner_size(LogicalSize::new(FULL_WINDOW_DEFAULT_W, FULL_WINDOW_DEFAULT_H))
            .with_min_inner_size(LogicalSize::new(FULL_WINDOW_MIN_W, FULL_WINDOW_MIN_H))
            .with_decorations(false)
            .with_visible(false)
            .with_window_icon(win_icon);
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            let taskbar_icon =
                Icon::from_rgba(smtc_identity::render_app_icon_rgba(64), 64, 64).ok();
            attrs = attrs.with_taskbar_icon(taskbar_icon);
        }

        let window = match event_loop.create_window(attrs) {
            Ok(w) => w,
            Err(err) => {
                tracing::error!("Failed to create winit window: {err}");
                event_loop.exit();
                return;
            }
        };

        apply_win11_dwm_attributes(&window, false);

        #[cfg(windows)]
        let (hwnd_raw, renderer, adapter_name, mem_c_renderer) = {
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
            (hwnd_raw, Some(d3d), name, read_process_memory_mb())
        };

        #[cfg(not(windows))]
        let (adapter_name, mem_c_renderer) =
            ("Software".to_string(), read_process_memory_mb());

        let egui_ctx = egui::Context::default();
        let in_egui_run = Arc::new(AtomicBool::new(false));
        let in_egui_run_cb = Arc::clone(&in_egui_run);
        let hidden_cb = Arc::clone(&self.hidden_flag);
        let proxy_repaint = deps.proxy.clone();
        egui_ctx.set_request_repaint_callback(move |info| {
            // In-frame widget repaints are handled once cleanly from `full_output.viewport_output`
            // without posting redundant `UserEvent` wakeups + `sync_awake()` locks every frame.
            // Suppress background repaint wakeups while hidden/minimized so idle pages stay trimmed.
            if in_egui_run_cb.load(Ordering::Acquire) || hidden_cb.load(Ordering::Acquire) {
                return;
            }
            if info.delay.is_zero() {
                let _ = proxy_repaint.send_event(UserEvent::RequestRepaint);
            } else {
                let _ = proxy_repaint.send_event(UserEvent::RequestRepaintAfter(info.delay));
            }
        });

        let proxy_audio = deps.proxy.clone();
        let proxy_hidden_media = deps.proxy.clone();
        let hidden_audio = Arc::clone(&self.hidden_flag);
        let engine_awake = deps.engine.clone();
        let awake_audio = Arc::clone(&self.awake);
        let awake_sync_queued = Arc::new(AtomicBool::new(false));
        let last_hidden_sig = Arc::new(std::sync::Mutex::new((false, 0u64, None::<u64>)));
        let rt_handle_audio = deps.rt.handle().clone();
        deps.engine.set_ui_wakeup(Arc::new(move || {
            let sent = dispatch_audio_ui_wakeup(&hidden_audio, || {
                let _ = proxy_audio.send_event(UserEvent::RequestRepaint);
            });
            if !sent && !awake_sync_queued.swap(true, Ordering::AcqRel) {
                // `notify_ui` can run while `AudioEngine`'s state mutex is held; defer `snapshot()`
                // onto Tokio so hidden playback keeps `awake`, ThumbBar, SMTC & Auto-Vibe synced without waking UI.
                let engine_bg = engine_awake.clone();
                let awake_bg = Arc::clone(&awake_audio);
                let queued_bg = Arc::clone(&awake_sync_queued);
                let last_sig_bg = Arc::clone(&last_hidden_sig);
                let proxy_bg = proxy_hidden_media.clone();
                rt_handle_audio.spawn(async move {
                    queued_bg.store(false, Ordering::Release);
                    let snap = engine_bg.snapshot();
                    let playing = snap.is_playing;
                    if let Ok(mut guard) = awake_bg.lock() {
                        if let Some(ref mut awake) = *guard {
                            awake.set(awake::Keep::of(playing));
                        }
                    }
                    let sig = (
                        playing,
                        snap.generation_id,
                        snap.active_track.as_ref().map(|t| t.id),
                    );
                    let changed = last_sig_bg.lock().is_ok_and(|mut prev| {
                        if *prev != sig {
                            *prev = sig;
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        let _ = proxy_bg.send_event(UserEvent::SyncMediaState);
                    }
                });
            }
        }));

        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(1024),
        );
        egui_state.set_max_texture_side(1024);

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
        let hidden_dl = Arc::clone(&self.hidden_flag);
        let proxy_dl = deps.proxy.clone();
        app.set_download_repaint_wakeup(Arc::new(move || {
            if !hidden_dl.load(Ordering::Acquire) {
                let _ = proxy_dl.send_event(UserEvent::RequestRepaint);
            }
        }));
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

        #[cfg(windows)]
        let (thumbbar, thumbbar_install_failed) = if app.taskbar_thumbbar_enabled() {
            let installed = Self::install_thumbbar_for(
                hwnd_raw,
                app.is_playing_live(),
                app.audio_engine(),
                egui_ctx.clone(),
                deps.proxy.clone(),
            );
            let failed = installed.is_none();
            (installed, failed)
        } else {
            (None, false)
        };

        #[cfg(windows)]
        let frameless =
            ui::window_frame::FramelessWindowHandle::install(hwnd_raw as *mut core::ffi::c_void);

        #[cfg(windows)]
        let tray = {
            let proxy_tray = deps.proxy.clone();
            let initial_tray = app.tray_state(true);
            tray::TrayHandle::install(
                hwnd_raw as *mut core::ffi::c_void,
                initial_tray,
                Arc::new(move |cmd| {
                    let _ = proxy_tray.send_event(UserEvent::Tray(cmd));
                }),
            )
        };

        window.set_visible(true);
        self.vis_gate = VisibilityGate::default();
        self.hidden_flag.store(false, Ordering::Release);
        self.window_focused = true;
        self.force_immediate_redraw = true;
        window.request_redraw();

        self.runtime = Some(ShellRuntime {
            #[cfg(windows)]
            frameless,
            #[cfg(windows)]
            tray,
            #[cfg(windows)]
            thumbbar,
            #[cfg(windows)]
            thumbbar_install_failed,
            window,
            #[cfg(windows)]
            hwnd_raw,
            proxy: deps.proxy,
            egui_ctx,
            in_egui_run,
            egui_state,
            wheel_glide: ui::wheel::Glide::default(),
            app_start: Instant::now(),
            #[cfg(windows)]
            renderer,
            app,
        });
        self.sync_awake();
        self.sync_thumbbar();
        self.sync_tray();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if let UserEvent::Tray(cmd) = event {
            match cmd {
                tray::TrayCmd::ToggleShow => {
                    let (visible, minimized) = self
                        .runtime
                        .as_ref()
                        .map(|rt| {
                            (
                                rt.window.is_visible().unwrap_or(true),
                                rt.window.is_minimized().unwrap_or(false),
                            )
                        })
                        .unwrap_or((true, false));
                    let focus_just_lost = self
                        .last_focus_lost_at
                        .is_some_and(|t| t.elapsed() <= Duration::from_millis(350));
                    match decide_tray_left_click(
                        visible,
                        minimized,
                        self.vis_gate.window_occluded,
                        self.window_focused,
                        focus_just_lost,
                    ) {
                        TrayClickAction::Show => self.show_from_tray(),
                        TrayClickAction::Hide => self.hide_to_tray(None),
                    }
                }
                tray::TrayCmd::ToggleMiniPlayer => {
                    let (visible, minimized) = self
                        .runtime
                        .as_ref()
                        .map(|rt| {
                            (
                                rt.window.is_visible().unwrap_or(true),
                                rt.window.is_minimized().unwrap_or(false),
                            )
                        })
                        .unwrap_or((true, false));
                    if minimized {
                        // Restore before snapshotting FullWindowGeometry so inner_size is non-zero.
                        self.show_from_tray();
                        self.toggle_mini_player();
                    } else {
                        self.toggle_mini_player();
                        if !visible {
                            self.show_from_tray();
                        }
                    }
                }
                tray::TrayCmd::PlayPause | tray::TrayCmd::Prev | tray::TrayCmd::Next => {
                    if let Some(ref mut rt) = self.runtime {
                        rt.app.handle_tray_media_cmd(&rt.egui_ctx, cmd);
                        rt.app.sync_background(&rt.egui_ctx);
                        if !self.vis_gate.is_hidden {
                            self.force_immediate_redraw = true;
                            rt.window.request_redraw();
                        }
                    }
                    self.sync_awake();
                    self.sync_thumbbar();
                    self.sync_tray();
                }
                tray::TrayCmd::Quit => {
                    self.quit_app(event_loop);
                }
            }
            return;
        }
        if matches!(event, UserEvent::SyncMediaState) {
            if let Some(ref mut rt) = self.runtime {
                rt.app.sync_background(&rt.egui_ctx);
            }
            self.sync_awake();
            self.sync_thumbbar();
            self.sync_tray();
            return;
        }
        self.sync_awake();
        self.sync_thumbbar();
        let Some(transition) = self.sync_visibility_and_trim(Instant::now(), None) else {
            return;
        };
        match transition {
            VisibilityTransition::BecameHidden => {
                self.enter_hidden(true);
                return;
            }
            VisibilityTransition::StillHidden => {
                if let Some(ref mut rt) = self.runtime {
                    rt.app.sync_background(&rt.egui_ctx);
                }
                self.enter_hidden(false);
                return;
            }
            VisibilityTransition::Restored => {
                self.exit_hidden();
                return;
            }
            VisibilityTransition::Visible => {}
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
            UserEvent::SyncMediaState | UserEvent::Tray(_) => {}
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self
            .runtime
            .as_ref()
            .is_none_or(|rt| rt.window.id() != window_id)
        {
            return;
        }

        if matches!(event, WindowEvent::CloseRequested) {
            self.handle_close_request(event_loop, None);
            return;
        }
        if let WindowEvent::Focused(focused) = event {
            self.window_focused = focused;
            if focused {
                self.last_focus_lost_at = None;
                self.occlusion_watcher.clear_on_wake();
            } else {
                self.last_focus_lost_at = Some(Instant::now());
                self.pending_pointer_reset = true;
                if let Some(ref mut rt) = self.runtime {
                    rt.app.cancel_row_drag(&rt.egui_ctx);
                }
            }
        }
        if self.occlusion_watcher.is_occluded()
            && DirectInputKind::from_window_event(&event).is_some()
            && !matches!(event, WindowEvent::Focused(false))
        {
            // Direct input/pointer/focus event wakes immediately from OS occlusion (0 ms)
            // without forcing Z-order walks on high-frequency unfocused cursor moves.
            self.occlusion_watcher.clear_on_wake();
        }
        if let WindowEvent::Occluded(occluded) = event {
            self.winit_occluded = occluded;
        }
        let resize_dims = if let WindowEvent::Resized(new_size) = event {
            if new_size.width > 0 && new_size.height > 0 {
                self.pending_resize = Some((new_size.width, new_size.height));
            }
            Some((new_size.width, new_size.height))
        } else {
            None
        };

        let Some(transition) = self.sync_visibility_and_trim(Instant::now(), resize_dims) else {
            return;
        };

        match transition {
            VisibilityTransition::BecameHidden => {
                self.enter_hidden(true);
                return;
            }
            VisibilityTransition::StillHidden => {
                self.enter_hidden(false);
                return;
            }
            VisibilityTransition::Restored => {
                self.exit_hidden();
                if matches!(event, WindowEvent::Occluded(false)) {
                    return;
                }
            }
            VisibilityTransition::Visible => {}
        }

        let Some(ref mut rt) = self.runtime else {
            return;
        };

        if let WindowEvent::MouseWheel { phase, .. } = &event {
            let egui_phase = match phase {
                winit::event::TouchPhase::Started => egui::TouchPhase::Start,
                winit::event::TouchPhase::Moved => egui::TouchPhase::Move,
                winit::event::TouchPhase::Ended => egui::TouchPhase::End,
                winit::event::TouchPhase::Cancelled => egui::TouchPhase::Cancel,
            };
            rt.wheel_glide.push_phase(egui_phase);
        }

        let resp = rt.egui_state.on_window_event(&rt.window, &event);
        let mut need_paced_redraw =
            resp.repaint && !matches!(event, WindowEvent::RedrawRequested);

        if let Some(kind) = DirectInputKind::from_window_event(&event) {
            let now = Instant::now();
            #[cfg(windows)]
            if kind == DirectInputKind::Discrete
                && rt.renderer.is_none()
                && self.d3d11_retry.is_exhausted()
            {
                self.d3d11_retry.reset_for_manual_wake();
            }
            self.pacer.refresh_from_window(&rt.window, now);
            if Self::apply_direct_input(
                &mut self.pacer,
                &mut self.next_repaint_at,
                &mut self.force_immediate_redraw,
                kind,
                now,
            ) {
                need_paced_redraw = false;
                rt.window.request_redraw();
            } else {
                need_paced_redraw = !self.force_immediate_redraw;
            }
        }

        match event {
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.record_normal_window_geometry();
            }
            WindowEvent::Resized(_) => {
                self.record_normal_window_geometry();
                if let Some((w, h)) = self.pending_resize.take() {
                    #[cfg(windows)]
                    let mut device_lost = false;
                    #[cfg(windows)]
                    if let Some(ref mut rt) = self.runtime {
                        if let Some(ref mut renderer) = rt.renderer {
                            if let Err(err) = renderer.resize(w, h) {
                                tracing::warn!("D3D11 resize failed: {err}");
                                if err.is_device_lost() {
                                    device_lost = true;
                                }
                            }
                        } else if w > 0 && h > 0 {
                            device_lost = true;
                        }
                    }
                    #[cfg(windows)]
                    if device_lost {
                        self.d3d11_retry.reset_for_manual_wake();
                        self.recover_d3d11_device();
                    }
                }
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
                        if wait >= MIN_RESCHEDULE_GAP {
                            self.schedule_repaint_at(now + wait);
                            return;
                        }
                    }
                }
                self.force_immediate_redraw = false;
                let frame_start = self.pacer.mark_frame_start(now);

                self.trimmed_for_idle = false;
                let mut raw_input = rt.egui_state.take_egui_input(&rt.window);
                if std::mem::take(&mut self.pending_pointer_reset) {
                    reset_pointer_input(&rt.egui_ctx, &mut raw_input);
                }
                rt.wheel_glide.smooth = rt.app.smooth_scroll();
                let frame_time_secs = frame_start
                    .saturating_duration_since(rt.app_start)
                    .as_secs_f64();
                let input_time = raw_input.time.unwrap_or(frame_time_secs);
                ui::row_drag::note_pointer(&rt.egui_ctx, &raw_input.events);
                let mut wheel_phases = rt.wheel_glide.take_phases();
                if rt.app.volume_by_wheel(
                    &rt.egui_ctx,
                    &mut raw_input.events,
                    &mut wheel_phases,
                    input_time,
                ) {
                    rt.wheel_glide.stop();
                }
                if rt.app.seek_by_wheel(
                    &rt.egui_ctx,
                    &mut raw_input.events,
                    &mut wheel_phases,
                    input_time,
                ) {
                    rt.wheel_glide.stop_coast();
                }
                rt.wheel_glide.restore_phases(wheel_phases);
                let predicted_dt = (1.0 / self.pacer.monitor_hz.max(1.0) as f32).clamp(0.001, 0.05);
                raw_input.predicted_dt = predicted_dt;
                let viewport_h = (size.height as f32 / rt.window.scale_factor().max(0.5) as f32)
                    .max(1.0);
                let glide_active = rt.wheel_glide.filter(
                    &mut raw_input.events,
                    input_time,
                    predicted_dt,
                    viewport_h,
                );
                let is_maximized = rt.window.is_maximized();
                let is_fullscreen = rt.window.fullscreen().is_some();
                rt.app.set_window_fullscreen(is_fullscreen);
                let mut win_actions = ui::WindowActions::default();
                let mut app_repaint: Option<Duration> = None;

                rt.in_egui_run.store(true, Ordering::Release);
                let full_output = rt.egui_ctx.run(raw_input, |ctx| {
                    (win_actions, app_repaint) = rt.app.update(ctx, is_maximized);
                });
                rt.in_egui_run.store(false, Ordering::Release);
                let tab_changed = rt.app.take_tab_changed();
                if tab_changed {
                    rt.wheel_glide.stop();
                }

                rt.egui_state
                    .handle_platform_output(&rt.window, full_output.platform_output);

                if win_actions.close {
                    self.handle_close_request(event_loop, Some(&full_output.textures_delta));
                    return;
                }
                if win_actions.minimize {
                    #[cfg(windows)]
                    if let Some(ref mut renderer) = rt.renderer {
                        if let Err(err) = renderer.apply_textures_delta(&full_output.textures_delta)
                        {
                            tracing::warn!("D3D11 texture upload before minimize failed: {err}");
                        }
                    }
                    rt.window.set_minimized(true);
                    self.occlusion_watcher.clear_on_wake();
                    self.vis_gate.update(
                        self.winit_occluded,
                        true,
                        rt.window.is_visible().unwrap_or(true),
                        self.vis_gate.zero_sized,
                    );
                    self.hidden_flag
                        .store(self.vis_gate.is_hidden, Ordering::Release);
                    rt.app.set_window_visibility(false, true);
                    self.sync_awake();
                    self.enter_hidden(true);
                    return;
                }
                if win_actions.toggle_fullscreen && !self.mini_player {
                    let next_fs = if is_fullscreen {
                        None
                    } else {
                        if !is_maximized {
                            if let Ok(outer) = rt.window.outer_position() {
                                #[cfg(windows)]
                                let scale = dpi_scale_for_hwnd(rt.hwnd_raw)
                                    .unwrap_or_else(|| rt.window.scale_factor())
                                    .max(0.5);
                                #[cfg(not(windows))]
                                let scale = rt.window.scale_factor().max(0.5);
                                self.last_normal_geom = Some(NormalWindowSnapshot {
                                    outer_pos: (outer.x, outer.y),
                                    inner_size: (size.width, size.height),
                                    scale_factor: scale,
                                });
                            }
                        }
                        Some(winit::window::Fullscreen::Borderless(None))
                    };
                    #[cfg(windows)]
                    if let Some(ref frameless) = rt.frameless {
                        frameless.set_state(false, next_fs.is_some());
                    }
                    rt.window.set_fullscreen(next_fs);
                    rt.window.request_redraw();
                }
                if win_actions.toggle_maximize && !self.mini_player {
                    if !is_maximized && !is_fullscreen {
                        if let Ok(outer) = rt.window.outer_position() {
                            #[cfg(windows)]
                            let scale = dpi_scale_for_hwnd(rt.hwnd_raw)
                                .unwrap_or_else(|| rt.window.scale_factor())
                                .max(0.5);
                            #[cfg(not(windows))]
                            let scale = rt.window.scale_factor().max(0.5);
                            self.last_normal_geom = Some(NormalWindowSnapshot {
                                outer_pos: (outer.x, outer.y),
                                inner_size: (size.width, size.height),
                                scale_factor: scale,
                            });
                        }
                    }
                    rt.window.set_maximized(!is_maximized);
                }
                let toggle_mini_after_frame = win_actions.toggle_mini_player;
                if win_actions.start_drag {
                    let _ = rt.window.drag_window();
                }
                if let Some(dir) = win_actions.start_resize {
                    if !self.mini_player && !is_fullscreen {
                        let _ = rt.window.drag_resize_window(dir);
                    }
                }

                let immediate_ui_repaint = full_output
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .is_some_and(|vp| vp.repaint_delay.is_zero());
                let scroll_active = (glide_active || rt.app.has_active_scroll()) && !tab_changed;
                let active_ui = scroll_active
                    || rt.app.has_active_animation()
                    || (rt.app.is_backdrop_animating() && self.window_focused)
                    || immediate_ui_repaint;
                let disc_active = rt.app.is_disc_motion_active();
                let equalizer_active = rt.app.is_equalizer_active();
                let playing_or_ambient = rt.app.is_shader_only_animating();
                #[cfg(windows)]
                let prev_had_kawarp = rt
                    .renderer
                    .as_ref()
                    .is_some_and(renderer::d3d11::D3d11Renderer::last_frame_had_kawarp);
                #[cfg(not(windows))]
                let prev_had_kawarp = false;
                self.pacer.mode = select_pace_mode(
                    scroll_active,
                    active_ui,
                    disc_active,
                    equalizer_active,
                    playing_or_ambient,
                    prev_had_kawarp,
                    self.window_focused,
                );

                let ppp = full_output.pixels_per_point;
                let clipped = rt.egui_ctx.tessellate(full_output.shapes, ppp);
                #[cfg(windows)]
                let mut device_lost = false;
                #[cfg(windows)]
                {
                    if let Some(ref mut renderer) = rt.renderer {
                        if renderer::d3d11::gpu_profile_enabled() {
                            renderer.set_profile_pace_mode(self.pacer.mode.as_str());
                        }
                        renderer.set_scroll_active(self.pacer.mode == PaceMode::Scroll);
                        if let Err(err) = renderer.render(
                            rt.app.clear_rgba(),
                            ppp,
                            &clipped,
                            &full_output.textures_delta,
                        ) {
                            tracing::warn!("D3D11 render failed: {err}");
                            if err.is_device_lost() {
                                device_lost = true;
                            }
                        }
                        self.pacer.mode = select_pace_mode(
                            scroll_active,
                            active_ui,
                            disc_active,
                            equalizer_active,
                            playing_or_ambient,
                            renderer.last_frame_had_kawarp(),
                            self.window_focused,
                        );
                    } else if !self.d3d11_retry.is_cooling_down(now)
                        && !self.d3d11_retry.is_exhausted()
                    {
                        device_lost = true;
                    }
                }
                self.high_res_timer.set_active(needs_high_res_timer(
                    self.pacer.mode,
                    self.vis_gate.is_hidden,
                ));
                #[cfg(windows)]
                if device_lost {
                    self.recover_d3d11_device();
                }

                let floor = self.pacer.gap_for(self.pacer.mode);

                if active_ui || (self.pacer.mode == PaceMode::Shader && app_repaint.is_some()) {
                    self.schedule_repaint_from(frame_start, floor);
                } else if let Some(delay) = app_repaint {
                    self.schedule_repaint_from(frame_start, delay.max(floor));
                }
                if let Some(vp) = full_output.viewport_output.get(&egui::ViewportId::ROOT) {
                    if !vp.repaint_delay.is_zero() && vp.repaint_delay < Duration::from_secs(2) {
                        self.schedule_repaint_from(frame_start, vp.repaint_delay.max(floor));
                    }
                }
                self.sync_awake();
                self.sync_thumbbar();
                self.sync_tray();
                if toggle_mini_after_frame {
                    self.toggle_mini_player();
                }
            }
            _ => {}
        }

        if need_paced_redraw {
            self.request_paced_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let Some(transition) = self.sync_visibility_and_trim(now, None) else {
            return;
        };
        match transition {
            VisibilityTransition::Restored => {
                self.exit_hidden();
                event_loop.set_control_flow(ControlFlow::Wait);
                return;
            }
            VisibilityTransition::BecameHidden => {
                self.enter_hidden(true);
            }
            VisibilityTransition::StillHidden => {
                self.enter_hidden(false);
            }
            VisibilityTransition::Visible => {}
        }

        if !self.vis_gate.is_hidden {
            if self.d3d11_retry.take_due(now, self.vis_gate.is_hidden) {
                #[cfg(windows)]
                if self
                    .runtime
                    .as_ref()
                    .is_some_and(|rt| rt.renderer.is_none())
                {
                    self.recover_d3d11_device();
                }
            }
            let Some(ref mut rt) = self.runtime else {
                return;
            };
            if let Some(deadline) = self.next_repaint_at {
                if now >= deadline {
                    self.next_repaint_at = None;
                    rt.window.request_redraw();
                    return;
                }
            } else if self
                .d3d11_retry
                .next_deadline(self.vis_gate.is_hidden)
                .is_none()
                && !self.trimmed_for_idle
            {
                self.high_res_timer.set_active(false);
                #[cfg(windows)]
                if let Some(ref mut renderer) = rt.renderer {
                    renderer.flush_and_trim();
                }
                self.trimmed_for_idle = true;
            }
        } else {
            self.high_res_timer.set_active(false);
        }

        let visible_deadline = earliest_deadline(
            self.next_repaint_at,
            self.d3d11_retry.next_deadline(self.vis_gate.is_hidden),
        );
        match compute_wait_deadline(
            self.vis_gate.is_hidden,
            visible_deadline,
            self.occlusion_watcher.next_deadline(),
            self.ws_trimmer.next_deadline(),
        ) {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("bong=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    smtc_identity::register_process_aumid_and_icon();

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
        hidden_flag: Arc::new(AtomicBool::new(false)),
        winit_occluded: false,
        occlusion_watcher: occluded::Watcher::default(),
        ws_trimmer: trim::Trimmer::default(),
        awake: Arc::new(Mutex::new(awake::Awake::spawn())),
        window_focused: true,
        last_focus_lost_at: None,
        pending_pointer_reset: false,
        mini_player: false,
        full_window_geom: None,
        last_normal_geom: None,
        pending_resize: None,
        force_immediate_redraw: false,
        pacer: FramePacer::new(Instant::now()),
        high_res_timer: HighResTimer::new(),
        d3d11_retry: D3d11RecoveryRetry::default(),
    };

    if let Err(err) = event_loop.run_app(&mut shell) {
        tracing::error!("winit event loop exited with error: {err}");
    }
}

fn should_persist_mini_player_pos(minimized: bool, outer_size: (u32, u32)) -> bool {
    !minimized && outer_size.0 > 0 && outer_size.1 > 0
}

fn effective_close_action(
    in_mini_player: bool,
    configured: bong::config::CloseAction,
) -> bong::config::CloseAction {
    if in_mini_player {
        bong::config::CloseAction::Exit
    } else {
        configured
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_reset_clears_held_modifiers() {
        let ctx = egui::Context::default();
        let held = egui::Modifiers::ALT | egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
        let mut raw_input = egui::RawInput {
            modifiers: held,
            ..Default::default()
        };
        let _ = ctx.run(raw_input.clone(), |ctx| {
            assert_eq!(ctx.input(|input| input.modifiers), held);
        });

        reset_pointer_input(&ctx, &mut raw_input);

        assert_eq!(ctx.input(|input| input.modifiers), egui::Modifiers::NONE);
        assert_eq!(raw_input.modifiers, egui::Modifiers::NONE);
    }

    #[test]
    fn pointer_reset_clears_held_button_before_focus_return_events() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(40.0, 40.0);
        let press = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![press.clone()],
                ..Default::default()
            },
            |ctx| assert!(ctx.input(|input| input.pointer.primary_down())),
        );

        let mut raw_input = egui::RawInput {
            events: vec![
                egui::Event::WindowFocused(true),
                egui::Event::PointerMoved(pos),
            ],
            ..Default::default()
        };
        reset_pointer_input(&ctx, &mut raw_input);
        assert!(matches!(raw_input.events[0], egui::Event::PointerGone));
        let _ = ctx.run(raw_input, |ctx| {
            ctx.input(|input| {
                assert!(input.focused);
                assert!(!input.pointer.primary_down());
                assert_eq!(input.pointer.hover_pos(), Some(pos));
            });
        });

        let _ = ctx.run(
            egui::RawInput {
                events: vec![press],
                ..Default::default()
            },
            |ctx| assert!(ctx.input(|input| input.pointer.primary_pressed())),
        );
    }

    #[test]
    fn visibility_gate_halts_while_occluded_or_minimized_and_wakes_on_restore() {
        let mut gate = VisibilityGate::default();
        assert!(!gate.is_hidden);
        assert_eq!(
            gate.update(false, false, true, false),
            VisibilityTransition::Visible
        );

        // Fullscreen game occludes window -> BecameHidden.
        assert_eq!(
            gate.update(true, false, true, false),
            VisibilityTransition::BecameHidden
        );
        assert!(gate.is_hidden);
        assert_eq!(
            gate.update(true, false, true, false),
            VisibilityTransition::StillHidden
        );

        // Minimized while occluded stays hidden; un-occluding while still minimized must NOT wake early.
        assert_eq!(
            gate.update(true, true, true, false),
            VisibilityTransition::StillHidden
        );
        assert_eq!(
            gate.update(false, true, true, false),
            VisibilityTransition::StillHidden
        );
        assert!(gate.is_hidden);

        // Restoring window transitions true -> false once (`Restored`).
        assert_eq!(
            gate.update(false, false, true, false),
            VisibilityTransition::Restored
        );
        assert!(!gate.is_hidden);

        // Zero-sized resize (`Resized(0, 0)`) halts immediately and wakes on non-zero restore.
        assert_eq!(
            gate.update(false, false, true, true),
            VisibilityTransition::BecameHidden
        );
        assert!(gate.is_hidden);
        assert_eq!(
            gate.update(false, false, true, false),
            VisibilityTransition::Restored
        );
        assert!(!gate.is_hidden);

        // Explicit window hide (`!is_visible`) also halts and wakes on show.
        assert_eq!(
            gate.update(false, false, false, false),
            VisibilityTransition::BecameHidden
        );
        assert!(gate.is_hidden);
        assert_eq!(
            gate.update(false, false, true, false),
            VisibilityTransition::Restored
        );

        // Shell repaint timer scheduling and RequestRepaint redraws are 100% suppressed while hidden.
        let now = Instant::now();
        let mut shell = BongShellApp {
            pending: None,
            runtime: None,
            next_repaint_at: Some(now + Duration::from_millis(16)),
            trimmed_for_idle: false,
            vis_gate: VisibilityGate {
                window_occluded: true,
                is_minimized: false,
                is_invisible: false,
                zero_sized: false,
                is_hidden: true,
            },
            hidden_flag: Arc::new(AtomicBool::new(true)),
            winit_occluded: true,
            occlusion_watcher: occluded::Watcher::default(),
            ws_trimmer: trim::Trimmer::default(),
            awake: Arc::new(Mutex::new(None)),
            window_focused: true,
            last_focus_lost_at: None,
            pending_pointer_reset: false,
            mini_player: false,
            full_window_geom: None,
            last_normal_geom: None,
            pending_resize: None,
            force_immediate_redraw: true,
            pacer: FramePacer::new(now),
            high_res_timer: HighResTimer::new(),
            d3d11_retry: D3d11RecoveryRetry::default(),
        };
        shell.enter_hidden(true);
        assert_eq!(shell.pacer.mode, PaceMode::Paused);
        assert_eq!(FramePacer::fps(144.0, shell.pacer.mode), 0.0);
        assert_eq!(shell.next_repaint_at, None);
        assert!(!shell.force_immediate_redraw);

        shell.schedule_repaint(Duration::from_millis(16));
        shell.request_paced_redraw();
        assert_eq!(
            shell.next_repaint_at, None,
            "hidden window must suppress all timed WaitUntil wakeups and background RequestRepaint redraws"
        );
        assert!(!shell.force_immediate_redraw);

        assert_eq!(
            shell.vis_gate.update(false, false, true, false),
            VisibilityTransition::Restored
        );
        shell.schedule_repaint_at(now + Duration::from_millis(500));
        assert_eq!(shell.next_repaint_at, Some(now + Duration::from_millis(500)));

        // Audio UI wakeup suppresses UserEvent::RequestRepaint while hidden and resumes on restore.
        let mut wakeups = 0u32;
        shell.enter_hidden(true);
        assert!(shell.hidden_flag.load(Ordering::Acquire));
        assert!(!dispatch_audio_ui_wakeup(&shell.hidden_flag, || {
            wakeups += 1;
        }));
        assert_eq!(wakeups, 0);

        shell.exit_hidden();
        assert!(!shell.hidden_flag.load(Ordering::Acquire));
        assert!(dispatch_audio_ui_wakeup(&shell.hidden_flag, || {
            wakeups += 1;
        }));
        assert_eq!(wakeups, 1);
    }

    #[test]
    fn frame_pacer_integer_divisor_scroll_shader_seekbar_and_0fps_paused_hidden() {
        use PaceMode::{Disc, Equalizer, Paused, Scroll, Seekbar, Shader, Ui};
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.override_hz = None;
        for (hz, full_rate, shader) in [
            (360.0, 120.0, 36.0),
            (240.0, 120.0, 240.0 / 7.0),
            (165.0, 82.5, 33.0),
            (144.0, 144.0, 36.0),
            (120.0, 120.0, 30.0),
            (75.0, 75.0, 25.0),
            (60.0, 60.0, 30.0),
        ] {
            pacer.monitor_hz = hz;
            let slack = if full_rate == hz { 0.9 } else { 1.0 };
            for mode in [Scroll, Ui, Disc] {
                assert_eq!(FramePacer::fps(hz, mode), full_rate);
                assert_eq!(pacer.gap_for(mode), Duration::from_secs_f64(slack / full_rate));
            }
            assert_eq!(FramePacer::fps(hz, Equalizer), 24.0);
            assert!((FramePacer::fps(hz, Shader) - shader).abs() < 1e-9);
            assert_eq!(FramePacer::fps(hz, Seekbar), 4.0);
            assert_eq!(FramePacer::fps(hz, Paused), 0.0);
        }

        // Mode selection: Scroll > Ui > Disc (focused) > Shader (focused) > Equalizer (focused) > Seekbar > Paused.
        assert_eq!(select_pace_mode(true, true, true, true, true, true, true), Scroll);
        assert_eq!(select_pace_mode(false, true, true, true, true, true, true), Ui);
        assert_eq!(select_pace_mode(false, false, true, true, true, true, true), Disc);
        assert_eq!(select_pace_mode(false, false, true, true, true, false, false), Seekbar);
        assert_eq!(select_pace_mode(false, false, false, true, true, false, true), Equalizer);
        assert_eq!(select_pace_mode(false, false, false, true, true, true, true), Shader);
        assert_eq!(select_pace_mode(false, false, false, true, true, false, false), Seekbar);
        assert_eq!(select_pace_mode(false, false, false, false, true, true, true), Shader);
        assert_eq!(select_pace_mode(false, false, false, false, true, true, false), Seekbar);
        assert_eq!(select_pace_mode(false, false, false, false, true, false, true), Seekbar);
        assert_eq!(select_pace_mode(false, false, false, false, false, true, true), Paused);
        assert_eq!(select_pace_mode(false, false, false, false, false, false, false), Paused);

        pacer.monitor_hz = 144.0;
        pacer.mode = Scroll;
        assert_eq!(pacer.min_ui_gap(), pacer.gap_for(Scroll));
        assert_eq!(pacer.gap_for(Equalizer), Duration::from_millis(42));
        assert_eq!(pacer.gap_for(Shader), Duration::from_secs_f64(1.0 / 36.0));
        assert_eq!(pacer.gap_for(Seekbar), Duration::from_millis(250));

        // The first frame runs immediately. The next input waits for the 144 Hz VSync gate.
        assert_eq!(pacer.remaining_gap(t0), None);
        pacer.mark_frame_start(t0);
        let wait = pacer.remaining_gap(t0 + Duration::from_millis(1)).unwrap();
        assert_eq!(wait, Duration::from_secs_f64(0.9 / 144.0) - Duration::from_millis(1));
        assert_eq!(pacer.remaining_gap(t0 + Duration::from_millis(7)), None);

        // In Shader mode, audio/UI wakeups must honor the 36 FPS (~27.78 ms) shader gap.
        pacer.mode = Shader;
        assert_eq!(pacer.min_ui_gap(), pacer.gap_for(Shader));
        assert!(pacer.remaining_gap(t0 + Duration::from_millis(25)).is_some());
        assert_eq!(pacer.remaining_gap(t0 + Duration::from_millis(28)), None);

        // In Seekbar mode, audio/UI wakeups must honor the 4 FPS (250 ms) seekbar gap.
        pacer.mode = Seekbar;
        assert_eq!(pacer.min_ui_gap(), Duration::from_millis(250));
        assert!(pacer.remaining_gap(t0 + Duration::from_millis(200)).is_some());
        assert_eq!(pacer.remaining_gap(t0 + Duration::from_millis(250)), None);

        // 1:1 VSync on 60 Hz keeps 0.9x slack; dev override pins the exact period.
        pacer.monitor_hz = 60.0;
        assert_eq!(pacer.gap_for(Scroll), Duration::from_secs_f64(0.9 / 60.0));
        pacer.override_hz = Some(60.0);
        assert_eq!(pacer.gap_for(Scroll), Duration::from_secs_f64(1.0 / 60.0));

        // HighResTimer activates ONLY for Scroll/Ui/Disc while visible, releasing immediately on Paused/Hidden/Drop.
        assert!(needs_high_res_timer(Scroll, false));
        assert!(needs_high_res_timer(Ui, false));
        assert!(needs_high_res_timer(Disc, false));
        assert!(!needs_high_res_timer(Equalizer, false));
        assert!(!needs_high_res_timer(Seekbar, false));
        assert!(!needs_high_res_timer(Paused, false));
        assert!(!needs_high_res_timer(Disc, true));

        let mut timer = HighResTimer::new();
        assert!(!timer.is_active());
        timer.set_active(needs_high_res_timer(Disc, false));
        assert!(timer.is_active());
        timer.set_active(needs_high_res_timer(Paused, false));
        assert!(!timer.is_active());
        timer.set_active(needs_high_res_timer(Scroll, false));
        assert!(timer.is_active());
        timer.set_active(needs_high_res_timer(Scroll, true));
        assert!(!timer.is_active());
        drop(timer);

        // Paused / minimized / occluded = 0 FPS: the visibility gate drops every redraw.
        let mut gate = VisibilityGate::default();
        gate.update(true, false, true, false);
        assert!(gate.is_hidden);
    }

    #[test]
    fn unfocused_throttles_shader_to_seekbar_and_focus_restores_shader_immediately() {
        use PaceMode::{Paused, Seekbar, Shader, Ui};

        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.monitor_hz = 144.0;
        pacer.mark_frame_start(t0);

        // Focused with Kawarp active -> Shader (36 FPS / ~27.78 ms).
        let mut window_focused = true;
        pacer.mode = select_pace_mode(false, false, false, false, true, true, window_focused);
        assert_eq!(pacer.mode, Shader);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 36.0);

        // WindowEvent::Focused(false) -> drops to Seekbar (4 FPS / 250 ms).
        window_focused = false;
        pacer.mode = select_pace_mode(false, false, false, false, true, true, window_focused);
        assert_eq!(pacer.mode, Seekbar);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 4.0);
        assert_eq!(pacer.gap_for(pacer.mode), Duration::from_millis(250));

        // WindowEvent::Focused(true) wakes immediately (0 ms Discrete) and restores Shader (36 FPS).
        let mut next_repaint_at = Some(t0 + Duration::from_millis(250));
        let mut force_immediate_redraw = false;
        let kind = DirectInputKind::from_window_event(&WindowEvent::Focused(true))
            .expect("Focused(true) is discrete");
        assert_eq!(kind, DirectInputKind::Discrete);
        assert!(BongShellApp::apply_direct_input(
            &mut pacer,
            &mut next_repaint_at,
            &mut force_immediate_redraw,
            kind,
            t0 + Duration::from_millis(5),
        ));
        assert_eq!(pacer.mode, Ui);
        assert_eq!(next_repaint_at, None);
        assert!(force_immediate_redraw);

        window_focused = true;
        pacer.mode = select_pace_mode(false, false, false, false, true, true, window_focused);
        assert_eq!(pacer.mode, Shader);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 36.0);

        // Minimized/hidden overrides everything to Paused (0 FPS) and suppresses RequestRepaint.
        let mut shell = BongShellApp {
            pending: None,
            runtime: None,
            next_repaint_at: Some(t0 + Duration::from_millis(55)),
            trimmed_for_idle: false,
            vis_gate: VisibilityGate::default(),
            hidden_flag: Arc::new(AtomicBool::new(false)),
            winit_occluded: false,
            occlusion_watcher: occluded::Watcher::default(),
            ws_trimmer: trim::Trimmer::default(),
            awake: Arc::new(Mutex::new(None)),
            window_focused: true,
            last_focus_lost_at: None,
            pending_pointer_reset: false,
            mini_player: false,
            full_window_geom: None,
            last_normal_geom: None,
            pending_resize: None,
            force_immediate_redraw: true,
            pacer,
            high_res_timer: HighResTimer::new(),
            d3d11_retry: D3d11RecoveryRetry::default(),
        };
        assert_eq!(
            shell.vis_gate.update(false, true, true, false),
            VisibilityTransition::BecameHidden
        );
        shell.enter_hidden(true);
        assert!(shell.ws_trimmer.is_trimmed());
        assert!(
            shell.ws_trimmer.next_deadline().is_some(),
            "minimize should schedule one 3s settled follow-up trim"
        );
        assert_eq!(shell.pacer.mode, Paused);
        assert_eq!(FramePacer::fps(144.0, shell.pacer.mode), 0.0);
        assert_eq!(shell.next_repaint_at, None);
        assert!(!shell.force_immediate_redraw);
        shell.request_paced_redraw();
        assert_eq!(shell.next_repaint_at, None);
        assert!(!shell.force_immediate_redraw);
        shell.exit_hidden();
        assert!(!shell.ws_trimmer.is_trimmed());
    }

    #[test]
    fn direct_user_input_wakes_immediately_from_seekbar_and_shader_while_background_stays_gated() {
        use PaceMode::{Scroll, Seekbar, Shader, Ui};

        let make_shell = |now: Instant, mode: PaceMode, deadline_ms: u64| {
            let mut pacer = FramePacer::new(now);
            pacer.monitor_hz = 144.0;
            pacer.override_hz = None;
            pacer.mark_frame_start(now); // background frame (input_driven_frame = false)
            pacer.mode = mode;
            BongShellApp {
                pending: None,
                runtime: None,
                next_repaint_at: Some(now + Duration::from_millis(deadline_ms)),
                trimmed_for_idle: false,
                vis_gate: VisibilityGate::default(),
                hidden_flag: Arc::new(AtomicBool::new(false)),
                winit_occluded: false,
                occlusion_watcher: occluded::Watcher::default(),
                ws_trimmer: trim::Trimmer::default(),
                awake: Arc::new(Mutex::new(None)),
                window_focused: true,
                last_focus_lost_at: None,
                pending_pointer_reset: false,
                mini_player: false,
                full_window_geom: None,
                last_normal_geom: None,
                pending_resize: None,
                force_immediate_redraw: false,
                pacer,
                high_res_timer: HighResTimer::new(),
                d3d11_retry: D3d11RecoveryRetry::default(),
            }
        };

        let t0 = Instant::now();
        let t_5ms = t0 + Duration::from_millis(5);

        // Background UserEvent::RequestRepaint in Seekbar (250 ms) and Shader (~27.78 ms) stays gated.
        let bg_seekbar = make_shell(t0, Seekbar, 250);
        let seekbar_wait = bg_seekbar.pacer.remaining_gap(t_5ms).unwrap();
        assert_eq!(seekbar_wait, Duration::from_millis(245));
        assert_eq!(bg_seekbar.pacer.mode, Seekbar);

        let bg_shader = make_shell(t0, Shader, 28);
        let shader_wait = bg_shader.pacer.remaining_gap(t_5ms).unwrap();
        assert!(shader_wait > Duration::from_millis(22) && shader_wait < Duration::from_millis(23));
        assert_eq!(bg_shader.pacer.mode, Shader);

        // Discrete MouseInput in Equalizer/Seekbar/Shader cancels sleep deadline, promotes to Ui, wakes 0 ms.
        for (mode, deadline) in [(PaceMode::Equalizer, 42), (Seekbar, 250), (Shader, 28)] {
            let mut shell = make_shell(t0, mode, deadline);
            assert!(BongShellApp::apply_direct_input(
                &mut shell.pacer,
                &mut shell.next_repaint_at,
                &mut shell.force_immediate_redraw,
                DirectInputKind::Discrete,
                t_5ms,
            ));
            assert_eq!(shell.pacer.mode, Ui);
            assert_eq!(shell.next_repaint_at, None);
            assert!(shell.force_immediate_redraw);
        }

        // CursorMoved NEVER forces InputRedraw::Immediate (neither from Paused nor Seekbar/Shader);
        // it returns InputRedraw::Paced and honors the 144 Hz UI gap.
        for (mode, deadline) in [(PaceMode::Paused, 0), (Seekbar, 250), (Shader, 28)] {
            let mut shell = make_shell(t0, mode, deadline);
            assert!(!BongShellApp::apply_direct_input(
                &mut shell.pacer,
                &mut shell.next_repaint_at,
                &mut shell.force_immediate_redraw,
                DirectInputKind::Move,
                t_5ms,
            ));
            assert_eq!(shell.pacer.mode, Ui);
            assert_eq!(shell.next_repaint_at, None);
            assert!(!shell.force_immediate_redraw);
            let ui_wait = shell.pacer.remaining_gap(t_5ms).unwrap();
            assert_eq!(ui_wait, Duration::from_secs_f64(0.9 / 144.0) - Duration::from_millis(5));

            // A discrete MouseInput (click/drag) 2 ms after CursorMoved still wakes immediately.
            let t_7ms = t_5ms + Duration::from_millis(2);
            assert!(BongShellApp::apply_direct_input(
                &mut shell.pacer,
                &mut shell.next_repaint_at,
                &mut shell.force_immediate_redraw,
                DirectInputKind::Discrete,
                t_7ms,
            ));
            assert!(shell.force_immediate_redraw);
        }

        // First wake-from-idle MouseWheel in Seekbar/Shader promotes to Scroll and wakes 0 ms;
        // subsequent wheel events follow the Scroll cadence (144 FPS on 144 Hz).
        for (mode, deadline) in [(Seekbar, 250), (Shader, 56)] {
            let mut shell = make_shell(t0, mode, deadline);
            assert!(BongShellApp::apply_direct_input(
                &mut shell.pacer,
                &mut shell.next_repaint_at,
                &mut shell.force_immediate_redraw,
                DirectInputKind::Wheel,
                t_5ms,
            ));
            assert_eq!(shell.pacer.mode, Scroll);
            assert_eq!(shell.next_repaint_at, None);
            assert!(shell.force_immediate_redraw);

            shell.force_immediate_redraw = false;
            shell.pacer.mark_frame_start(t_5ms);
            let t_7ms = t_5ms + Duration::from_millis(2);
            assert!(!BongShellApp::apply_direct_input(
                &mut shell.pacer,
                &mut shell.next_repaint_at,
                &mut shell.force_immediate_redraw,
                DirectInputKind::Wheel,
                t_7ms,
            ));
            assert_eq!(shell.pacer.mode, Scroll);
            assert!(shell.pacer.remaining_gap(t_7ms).is_some());
        }

        // Event classification covers WindowEvent::Focused, Resized, Ime, Moved.
        assert_eq!(
            DirectInputKind::from_window_event(&WindowEvent::Focused(true)),
            Some(DirectInputKind::Discrete)
        );
        assert_eq!(
            DirectInputKind::from_window_event(&WindowEvent::Ime(winit::event::Ime::Enabled)),
            Some(DirectInputKind::Discrete)
        );
        assert_eq!(
            DirectInputKind::from_window_event(&WindowEvent::Resized(
                winit::dpi::PhysicalSize::new(1000, 700)
            )),
            Some(DirectInputKind::Discrete)
        );
        assert_eq!(
            DirectInputKind::from_window_event(&WindowEvent::Moved(
                winit::dpi::PhysicalPosition::new(10, 20)
            )),
            Some(DirectInputKind::Move)
        );
    }

    #[test]
    fn compute_wait_deadline_suppresses_repaints_while_hidden_and_picks_earliest_housekeeping() {
        let t0 = Instant::now();
        let repaint = t0 + Duration::from_millis(250);
        let occ = t0 + Duration::from_secs(1);
        let trim = t0 + trim::AFTER;

        // Hidden suppresses repaint deadlines, keeping only trim / occlusion wakeups.
        assert_eq!(compute_wait_deadline(true, Some(repaint), None, None), None);
        assert_eq!(
            compute_wait_deadline(true, Some(repaint), None, Some(trim)),
            Some(trim)
        );
        assert_eq!(
            compute_wait_deadline(true, Some(repaint), Some(occ), Some(trim)),
            Some(occ)
        );

        // Visible uses the earliest of repaint and occlusion poll.
        assert_eq!(
            compute_wait_deadline(false, Some(repaint), Some(occ), None),
            Some(repaint)
        );
        assert_eq!(compute_wait_deadline(false, None, Some(occ), None), Some(occ));
        assert_eq!(compute_wait_deadline(false, None, None, None), None);
    }

    #[test]
    fn minimize_trims_immediately_while_occlusion_schedules_2s_wait_until_and_resets_on_restore() {
        let t0 = Instant::now();
        let mut shell = BongShellApp {
            pending: None,
            runtime: None,
            next_repaint_at: Some(t0 + Duration::from_millis(16)),
            trimmed_for_idle: false,
            vis_gate: VisibilityGate::default(),
            hidden_flag: Arc::new(AtomicBool::new(false)),
            winit_occluded: false,
            occlusion_watcher: occluded::Watcher::default(),
            ws_trimmer: trim::Trimmer::default(),
            awake: Arc::new(Mutex::new(None)),
            window_focused: false,
            last_focus_lost_at: None,
            pending_pointer_reset: false,
            mini_player: false,
            full_window_geom: None,
            last_normal_geom: None,
            pending_resize: None,
            force_immediate_redraw: false,
            pacer: FramePacer::new(t0),
            high_res_timer: HighResTimer::new(),
            d3d11_retry: D3d11RecoveryRetry::default(),
        };

        // Fullscreen occlusion (not minimized): does NOT trim immediately, schedules 2s WaitUntil.
        assert_eq!(
            shell.vis_gate.update(true, false, true, false),
            VisibilityTransition::BecameHidden
        );
        assert!(!shell.ws_trimmer.update(true, t0));
        shell.enter_hidden(true);
        assert!(!shell.ws_trimmer.is_trimmed());
        assert_eq!(shell.ws_trimmer.next_deadline(), Some(t0 + Duration::from_secs(2)));
        assert_eq!(
            compute_wait_deadline(
                shell.vis_gate.is_hidden,
                shell.next_repaint_at,
                None,
                shell.ws_trimmer.next_deadline(),
            ),
            Some(t0 + Duration::from_secs(2))
        );

        // 2s deadline fires trim once and clears WaitUntil deadline.
        assert!(shell.ws_trimmer.update(true, t0 + Duration::from_secs(2)));
        assert!(shell.ws_trimmer.is_trimmed());
        assert_eq!(shell.ws_trimmer.next_deadline(), None);

        // Restore resets ws_trimmer so a subsequent minimize cycle trims immediately again.
        assert_eq!(
            shell.vis_gate.update(false, false, true, false),
            VisibilityTransition::Restored
        );
        shell.exit_hidden();
        assert!(!shell.ws_trimmer.is_trimmed());
        assert_eq!(shell.ws_trimmer.next_deadline(), None);

        // Minimize trims immediately inside enter_hidden and schedules ONE 3s settled follow-up.
        assert_eq!(
            shell.vis_gate.update(false, true, true, false),
            VisibilityTransition::BecameHidden
        );
        shell.enter_hidden(true);
        assert!(shell.ws_trimmer.is_trimmed());
        let followup = shell
            .ws_trimmer
            .next_deadline()
            .expect("minimize schedules one 3s settled follow-up trim");
        assert!(shell.ws_trimmer.update(true, followup));
        assert_eq!(shell.ws_trimmer.next_deadline(), None);
        assert!(!shell.ws_trimmer.update(true, followup + Duration::from_secs(5)));
    }

    #[test]
    fn backdrop_crossfade_promotes_to_ui_72fps_when_focused_and_settles_to_28ms_shader() {
        use PaceMode::{Paused, Seekbar, Shader, Ui};

        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0);
        pacer.monitor_hz = 144.0;

        pacer.override_hz = None;

        // While backdrop crossfade is animating on a focused window, promote to Ui at 144 Hz.
        let focused = true;
        let backdrop_animating = true;
        let active_ui = backdrop_animating && focused;
        pacer.mode = select_pace_mode(false, active_ui, false, false, true, true, focused);
        assert_eq!(pacer.mode, Ui);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 144.0);
        assert_eq!(pacer.gap_for(pacer.mode), Duration::from_secs_f64(0.9 / 144.0));

        // Once crossfade settles while focused playing with Kawarp: step back down to Shader (~28 ms / 36 FPS).
        let backdrop_animating = false;
        let active_ui = backdrop_animating && focused;
        pacer.mode = select_pace_mode(false, active_ui, false, false, true, true, focused);
        assert_eq!(pacer.mode, Shader);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 36.0);
        let shader_gap = pacer.gap_for(pacer.mode);
        assert!(
            shader_gap >= Duration::from_millis(27) && shader_gap <= Duration::from_millis(28),
            "expected ~27.78ms Shader gap on 144 Hz, got {shader_gap:?}"
        );

        // Unfocused backdrop crossfade must stay game-safe at Seekbar (4 FPS / 250 ms).
        let unfocused = false;
        let active_ui_unfocused = true && unfocused;
        pacer.mode = select_pace_mode(false, active_ui_unfocused, false, false, true, true, unfocused);
        assert_eq!(pacer.mode, Seekbar);
        assert_eq!(pacer.gap_for(pacer.mode), Duration::from_millis(250));

        // Paused after crossfade settles -> 0 FPS (Paused).
        pacer.mode = select_pace_mode(false, false, false, false, false, true, focused);
        assert_eq!(pacer.mode, Paused);
        assert_eq!(FramePacer::fps(144.0, pacer.mode), 0.0);
    }

    #[test]
    fn hide_to_tray_triggers_immediate_trim_and_3s_settled_followup() {
        let t0 = Instant::now();
        let mut shell = BongShellApp {
            pending: None,
            runtime: None,
            next_repaint_at: Some(t0 + Duration::from_millis(16)),
            trimmed_for_idle: false,
            vis_gate: VisibilityGate::default(),
            hidden_flag: Arc::new(AtomicBool::new(false)),
            winit_occluded: false,
            occlusion_watcher: occluded::Watcher::default(),
            ws_trimmer: trim::Trimmer::default(),
            awake: Arc::new(Mutex::new(None)),
            window_focused: true,
            last_focus_lost_at: None,
            pending_pointer_reset: false,
            mini_player: false,
            full_window_geom: None,
            last_normal_geom: None,
            pending_resize: None,
            force_immediate_redraw: true,
            pacer: FramePacer::new(t0),
            high_res_timer: HighResTimer::new(),
            d3d11_retry: D3d11RecoveryRetry::default(),
        };

        assert_eq!(
            shell.vis_gate.update(false, false, false, false),
            VisibilityTransition::BecameHidden
        );
        assert!(shell.vis_gate.is_invisible);
        shell.enter_hidden(true);
        assert!(shell.ws_trimmer.is_trimmed());
        assert!(shell.ws_trimmer.next_deadline().is_some());
        assert_eq!(shell.pacer.mode, PaceMode::Paused);
        assert_eq!(shell.next_repaint_at, None);
    }

    #[test]
    fn mini_player_geometry_clamp_and_default_bottom_right_work_area() {
        let work = WorkAreaRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let win_size = (364, 116);
        assert_eq!(
            default_mini_player_pos(win_size, work, 16),
            (1920 - 364 - 16, 1032 - 116 - 16)
        );
        assert_eq!(
            resolve_mini_player_pos(None, win_size, work, 16),
            (1540, 900)
        );
        // Saved off-screen position (e.g. disconnected monitor) clamps inside active work area.
        assert_eq!(
            resolve_mini_player_pos(Some((3000, 1500)), win_size, work, 16),
            (1920 - 364, 1032 - 116)
        );
        assert_eq!(
            resolve_mini_player_pos(Some((-500, -40)), win_size, work, 16),
            (0, 0)
        );
    }

    #[test]
    fn tray_left_click_toggles_visibility_and_handles_taskbar_focus_steal() {
        // Hidden or minimized -> always Show.
        assert_eq!(
            decide_tray_left_click(false, false, false, false, false),
            TrayClickAction::Show
        );
        assert_eq!(
            decide_tray_left_click(true, true, false, false, false),
            TrayClickAction::Show
        );
        // Visible and focused (or taskbar just stole focus on tray click) -> Hide.
        assert_eq!(
            decide_tray_left_click(true, false, false, true, false),
            TrayClickAction::Hide
        );
        assert_eq!(
            decide_tray_left_click(true, false, false, false, true),
            TrayClickAction::Hide
        );
        // Visible behind other windows (not recently focused) -> Show (restore to foreground).
        assert_eq!(
            decide_tray_left_click(true, false, false, false, false),
            TrayClickAction::Show
        );
    }

    #[test]
    fn close_action_always_exits_from_mini_player_and_respects_config_in_full_window() {
        use bong::config::CloseAction;

        assert_eq!(
            effective_close_action(false, CloseAction::MinimizeToTray),
            CloseAction::MinimizeToTray
        );
        assert_eq!(
            effective_close_action(false, CloseAction::SwitchToMiniPlayer),
            CloseAction::SwitchToMiniPlayer
        );
        assert_eq!(
            effective_close_action(false, CloseAction::Exit),
            CloseAction::Exit
        );

        for configured in CloseAction::ALL {
            assert_eq!(
                effective_close_action(true, configured),
                CloseAction::Exit,
                "closing while in mini player must always exit cleanly"
            );
        }
    }

    #[test]
    fn mini_player_pos_persistence_skips_minimized_or_zero_sized_window() {
        assert!(should_persist_mini_player_pos(false, (364, 116)));
        assert!(!should_persist_mini_player_pos(true, (364, 116)));
        assert!(!should_persist_mini_player_pos(false, (0, 116)));
        assert!(!should_persist_mini_player_pos(false, (364, 0)));
    }

    #[test]
    fn mini_player_roundtrip_preserves_normal_maximized_fullscreen_monitor_and_dpi() {
        let mon_a = WorkAreaRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let mon_b = WorkAreaRect {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1380,
        };

        // 1) Normal window on Monitor A (100% DPI): exact rect restored on Monitor A even if
        // Mini Player was moved to Monitor B.
        let normal_geom = snapshot_full_window_geometry(
            false,
            false,
            Some((220, 140)),
            (1160, 740),
            1.0,
            mon_a,
            None,
        );
        assert_eq!(normal_geom.monitor_work_area, mon_a);
        assert!(!normal_geom.maximized);
        assert!(!normal_geom.fullscreen);
        let normal_plan = plan_full_window_restore(normal_geom, mon_a, 1.0);
        assert_eq!(
            normal_plan,
            FullWindowRestorePlan {
                normal_pos: (220, 140),
                normal_size: (1160, 740),
                maximized: false,
                fullscreen: false,
            }
        );

        // 2) Maximized window on Monitor A: preserves cached normal restore rect, Monitor A,
        // and maximized=true instead of overwriting normal size with maximized dimensions.
        let cached_normal = NormalWindowSnapshot {
            outer_pos: (180, 110),
            inner_size: (1100, 700),
            scale_factor: 1.0,
        };
        let max_geom = snapshot_full_window_geometry(
            true,
            false,
            None,
            (1920, 1032),
            1.0,
            mon_a,
            Some(cached_normal),
        );
        assert!(max_geom.maximized);
        assert!(!max_geom.fullscreen);
        assert_eq!(max_geom.normal_outer_pos, Some((180, 110)));
        assert_eq!(max_geom.normal_inner_size, (1100, 700));
        let max_plan = plan_full_window_restore(max_geom, mon_a, 1.0);
        assert_eq!(
            max_plan,
            FullWindowRestorePlan {
                normal_pos: (180, 110),
                normal_size: (1100, 700),
                maximized: true,
                fullscreen: false,
            }
        );

        // 3) Fullscreen window on Monitor B (150% DPI): preserves fullscreen=true, Monitor B,
        // and Win32 placement normal rect fallback when no cached normal snapshot exists.
        let fs_geom = snapshot_full_window_geometry(
            false,
            true,
            None,
            (2560, 1440),
            1.5,
            mon_b,
            Some(NormalWindowSnapshot {
                outer_pos: (2100, 180),
                inner_size: (1740, 1110),
                scale_factor: 1.5,
            }),
        );
        assert!(fs_geom.fullscreen);
        assert!(!fs_geom.maximized);
        assert_eq!(fs_geom.monitor_work_area, mon_b);
        let fs_plan = plan_full_window_restore(fs_geom, mon_b, 1.5);
        assert_eq!(
            fs_plan,
            FullWindowRestorePlan {
                normal_pos: (2100, 180),
                normal_size: (1740, 1110),
                maximized: false,
                fullscreen: true,
            }
        );

        // 4) Cross-DPI fallback when Monitor B (150% DPI) was disconnected while in Mini Player:
        // scales logical size cleanly from 1.5x -> 1.0x and clamps inside remaining Monitor A.
        let fallback_plan = plan_full_window_restore(fs_geom, mon_a, 1.0);
        assert_eq!(fallback_plan.normal_size, (1160, 740));
        assert_eq!(fallback_plan.normal_pos, (1920 - 1160, 180));
        assert!(fallback_plan.fullscreen);
    }

    #[test]
    fn d3d11_paused_recovery_retry_schedules_bounded_backoff_and_wakes_event_loop() {
        let t0 = Instant::now();
        let mut retry = D3d11RecoveryRetry::default();
        assert_eq!(retry.next_deadline(false), None);
        assert!(!retry.is_exhausted());

        // Exponential backoff capped at 2000ms and bounded to D3D11_RECOVERY_MAX_ATTEMPTS.
        let expected_ms = [250u64, 500, 1000, 2000, 2000, 2000, 2000, 2000];
        let mut now = t0;
        for (idx, &ms) in expected_ms.iter().enumerate() {
            let deadline = retry
                .on_failure(now, false)
                .unwrap_or_else(|| panic!("attempt {idx} must schedule retry"));
            assert_eq!(deadline, now + Duration::from_millis(ms));

            // Even while Paused (next_repaint_at == None), WaitUntil wakes at retry deadline.
            let visible_deadline = earliest_deadline(None, retry.next_deadline(false));
            assert_eq!(
                compute_wait_deadline(false, visible_deadline, None, None),
                Some(deadline)
            );
            // Cooldown prevents spamming recovery before the timer expires.
            assert!(retry.is_cooling_down(now + Duration::from_millis(1)));
            assert!(!retry.take_due(now + Duration::from_millis(ms - 1), false));

            // Firing at deadline clears pending timer and requests one recovery attempt.
            now = deadline;
            assert!(retry.take_due(now, false));
            assert_eq!(retry.next_deadline(false), None);
            assert!(!retry.take_due(now, false));
        }

        // Beyond max attempts, retry stops scheduling (bounded, no infinite wake loop).
        assert!(retry.is_exhausted());
        assert_eq!(retry.on_failure(now, false), None);
        assert_eq!(retry.next_deadline(false), None);

        // Manual restore/input resets retry budget so user can always recover later.
        retry.reset_for_manual_wake();
        assert!(!retry.is_exhausted());
        let after_reset = retry.on_failure(now, false).expect("fresh budget after reset");
        assert_eq!(after_reset, now + Duration::from_millis(250));

        // Hidden window suppresses retry timers completely (0 background wakeups).
        assert_eq!(retry.next_deadline(true), None);
        assert!(!retry.take_due(after_reset, true));
        assert_eq!(retry.on_failure(now, true), None);

        // Successful recovery clears attempts and pending deadlines.
        retry.on_success();
        assert!(!retry.is_exhausted());
        assert_eq!(retry.next_deadline(false), None);
    }
}
