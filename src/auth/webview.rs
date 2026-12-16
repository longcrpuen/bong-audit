use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::{AuthCredentials, SecretToken, SignInResult};

#[cfg(windows)]
const DATADOME_GRACE_POLL_INTERVAL_MS: u32 = 350;
const DATADOME_GRACE_DEADLINE: Duration = Duration::from_secs(5);

static SIGNIN_ACTIVE: AtomicBool = AtomicBool::new(false);

struct SignInActiveGuard;

impl Drop for SignInActiveGuard {
    fn drop(&mut self) {
        SIGNIN_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Spawns an ephemeral Win32 + WebView2 popup window for `https://soundcloud.com/signin`.
/// The WebView2 controller, environment, and popup window are immediately closed and destroyed
/// as soon as `oauth_token` is captured or the user closes the window.
pub fn spawn_soundcloud_signin(
    user_data_dir: PathBuf,
    wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
) -> mpsc::Receiver<SignInResult> {
    let (tx, rx) = mpsc::channel();
    if SIGNIN_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        let _ = tx.send(SignInResult::Failed(
            "Cửa sổ đăng nhập SoundCloud đang mở".to_string(),
        ));
        if let Some(cb) = wakeup {
            cb();
        }
        return rx;
    }

    #[cfg(windows)]
    {
        let tx_thread = tx.clone();
        let wakeup_thread = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("bong-webview2-auth".to_string())
            .spawn(move || {
                let _guard = SignInActiveGuard;
                let result = win::run_signin_window(&user_data_dir);
                let _ = tx_thread.send(result);
                if let Some(cb) = wakeup_thread {
                    cb();
                }
            })
        {
            SIGNIN_ACTIVE.store(false, Ordering::SeqCst);
            let _ = tx.send(SignInResult::Failed(format!(
                "Không thể khởi tạo luồng đăng nhập: {err}"
            )));
            if let Some(cb) = wakeup {
                cb();
            }
        }
    }

    #[cfg(not(windows))]
    {
        let _ = user_data_dir;
        let _guard = SignInActiveGuard;
        let _ = tx.send(SignInResult::Unavailable(
            "Đăng nhập WebView2 chỉ hỗ trợ trên Windows".to_string(),
        ));
        if let Some(cb) = wakeup {
            cb();
        }
    }

    rx
}

/// Computes DPI-scaled, work-area-clamped, centered `(x, y, width, height)` for the WebView2
/// sign-in popup from logical `1024x760` dimensions.
pub(crate) fn compute_signin_popup_bounds(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    dpi_x: u32,
    dpi_y: u32,
) -> (i32, i32, i32, i32) {
    const LOGICAL_W: i64 = 1024;
    const LOGICAL_H: i64 = 760;
    let eff_dpi_x = i64::from(dpi_x.clamp(72, 480));
    let eff_dpi_y = i64::from(dpi_y.clamp(72, 480));
    let scaled_w = ((LOGICAL_W * eff_dpi_x + 48) / 96) as i32;
    let scaled_h = ((LOGICAL_H * eff_dpi_y + 48) / 96) as i32;
    let work_w = (work_right - work_left).max(400);
    let work_h = (work_bottom - work_top).max(360);
    let w = scaled_w.min(work_w);
    let h = scaled_h.min(work_h);
    let x = work_left + ((work_w - w) / 2).max(0);
    let y = work_top + ((work_h - h) / 2).max(0);
    (x, y, w, h)
}

/// Accepts `oauth_token` cookies strictly on `soundcloud.com` / `.soundcloud.com`,
/// and `datadome` cookies on `soundcloud.com`, `.soundcloud.com`, `api-v2.soundcloud.com`,
/// or `.api-v2.soundcloud.com`.
pub(crate) fn is_soundcloud_cookie_domain(cookie_name: &str, domain: &str) -> bool {
    let trimmed = domain.trim();
    let host = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if host.eq_ignore_ascii_case("soundcloud.com") {
        return true;
    }
    cookie_name == "datadome" && host.eq_ignore_ascii_case("api-v2.soundcloud.com")
}

#[derive(Debug)]
pub(crate) enum CookieCaptureDecision {
    ContinuePolling,
    WaitForDataDome { first_observation: bool },
    Finish(AuthCredentials),
}

pub(crate) fn evaluate_cookie_capture(
    captured_oauth: Option<SecretToken>,
    captured_datadome: Option<SecretToken>,
    oauth_first_seen_at: &mut Option<Instant>,
    pending_oauth: &mut Option<SecretToken>,
    now: Instant,
    grace_deadline: Duration,
) -> CookieCaptureDecision {
    if let Some(oauth) = captured_oauth {
        *pending_oauth = Some(oauth);
    }
    if pending_oauth.is_none() {
        return CookieCaptureDecision::ContinuePolling;
    }
    if captured_datadome.is_some() {
        let Some(oauth) = pending_oauth.take() else {
            return CookieCaptureDecision::ContinuePolling;
        };
        return CookieCaptureDecision::Finish(AuthCredentials::new(oauth, captured_datadome));
    }
    let first_observation = oauth_first_seen_at.is_none();
    let first_seen = *oauth_first_seen_at.get_or_insert(now);
    if now.saturating_duration_since(first_seen) >= grace_deadline {
        let Some(oauth) = pending_oauth.take() else {
            return CookieCaptureDecision::ContinuePolling;
        };
        return CookieCaptureDecision::Finish(AuthCredentials::new(oauth, None));
    }
    CookieCaptureDecision::WaitForDataDome { first_observation }
}

#[cfg(windows)]
mod win {
    use core::ffi::c_void;
    use std::mem::size_of;
    use std::path::Path;

    use std::time::Instant;

    use tracing::warn;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_2,
        ICoreWebView2Controller, ICoreWebView2Cookie, ICoreWebView2Environment,
        ICoreWebView2Settings2,
    };
    use webview2_com::{
        CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler,
        NavigationCompletedEventHandler, SourceChangedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, IDC_ARROW,
        KillTimer, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        SPI_GETWORKAREA, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_DPICHANGED, WM_SIZE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::{Interface, PCWSTR, w};

    use super::{
        CookieCaptureDecision, DATADOME_GRACE_DEADLINE, DATADOME_GRACE_POLL_INTERVAL_MS,
        compute_signin_popup_bounds, evaluate_cookie_capture, is_soundcloud_cookie_domain,
    };
    use crate::auth::{SecretToken, SignInResult};

    const SIGNIN_URL: PCWSTR = w!("https://soundcloud.com/signin");
    const COOKIE_TARGET_URL: PCWSTR = w!("https://api-v2.soundcloud.com");
    const WINDOW_CLASS: PCWSTR = w!("BongSoundCloudAuthWindow");
    const WINDOW_TITLE: PCWSTR = w!("Đăng nhập SoundCloud — Bông");
    const WM_AUTH_FINISH: u32 = WM_APP + 1;
    const COOKIE_POLL_TIMER_ID: usize = 1;
    const COOKIE_POLL_INTERVAL_MS: u32 = 900;

    struct ComInitGuard;

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            // SAFETY: Balanced with `CoInitializeEx` on this STA thread.
            unsafe {
                CoUninitialize();
            }
        }
    }

    #[derive(Default)]
    struct AuthWindowState {
        environment: Option<ICoreWebView2Environment>,
        controller: Option<ICoreWebView2Controller>,
        webview: Option<ICoreWebView2>,
        result: Option<SignInResult>,
        checking_cookies: bool,
        oauth_first_seen_at: Option<Instant>,
        pending_oauth: Option<SecretToken>,
        nav_token: i64,
        source_token: i64,
        closed: bool,
    }

    struct WebViewHandles {
        webview: Option<ICoreWebView2>,
        controller: Option<ICoreWebView2Controller>,
        environment: Option<ICoreWebView2Environment>,
        nav_token: i64,
        source_token: i64,
    }

    impl WebViewHandles {
        /// Closes and drops COM handles strictly after any `&mut AuthWindowState` borrow has ended,
        /// so synchronous Win32/COM re-entrancy inside `Close()` cannot alias `AuthWindowState`.
        fn close_and_release(mut self) {
            if let Some(ref wv) = self.webview {
                if self.nav_token != 0 {
                    let _ = unsafe {
                        wv.remove_NavigationCompleted(
                            windows::Win32::System::WinRT::EventRegistrationToken {
                                value: self.nav_token,
                            },
                        )
                    };
                    self.nav_token = 0;
                }
                if self.source_token != 0 {
                    let _ = unsafe {
                        wv.remove_SourceChanged(
                            windows::Win32::System::WinRT::EventRegistrationToken {
                                value: self.source_token,
                            },
                        )
                    };
                    self.source_token = 0;
                }
            }
            if let Some(ref ctrl) = self.controller {
                let _ = unsafe { ctrl.Close() };
            }
            self.webview = None;
            self.controller = None;
            self.environment = None;
        }
    }

    impl AuthWindowState {
        fn take_webview_handles(&mut self) -> WebViewHandles {
            let nav_token = std::mem::take(&mut self.nav_token);
            let source_token = std::mem::take(&mut self.source_token);
            WebViewHandles {
                webview: self.webview.take(),
                controller: self.controller.take(),
                environment: self.environment.take(),
                nav_token,
                source_token,
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn state_mut<'a>(hwnd: HWND) -> Option<&'a mut AuthWindowState> {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AuthWindowState;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &mut *ptr })
        }
    }

    fn finish_with(hwnd: HWND, result: SignInResult) {
        if let Some(state) = unsafe { state_mut(hwnd) } {
            if state.result.is_none() {
                state.result = Some(result);
            }
        }
        unsafe {
            let _ = PostMessageW(hwnd, WM_AUTH_FINISH, WPARAM(0), LPARAM(0));
        }
    }

    fn resize_webview_to_client(hwnd: HWND, ctrl: &ICoreWebView2Controller) {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
            let _ = unsafe { ctrl.SetBounds(rect) };
        }
    }

    fn trigger_cookie_check(hwnd: HWND) {
        let Some(state) = (unsafe { state_mut(hwnd) }) else {
            return;
        };
        if state.closed || state.checking_cookies || state.result.is_some() {
            return;
        }
        let Some(ref webview) = state.webview else {
            return;
        };
        let Ok(webview2) = webview.cast::<ICoreWebView2_2>() else {
            return;
        };
        let Ok(cookie_mgr) = (unsafe { webview2.CookieManager() }) else {
            return;
        };

        state.checking_cookies = true;
        let handler = GetCookiesCompletedHandler::create(Box::new(move |res, list| {
            let mut captured_oauth: Option<SecretToken> = None;
            let mut captured_datadome: Option<SecretToken> = None;
            if res.is_ok() {
                if let Some(cookies) = list {
                    let mut count = 0u32;
                    if unsafe { cookies.Count(&mut count) }.is_ok() {
                        for idx in 0..count {
                            let Ok(cookie) = (unsafe { cookies.GetValueAtIndex(idx) }) else {
                                continue;
                            };
                            match extract_auth_cookie(&cookie) {
                                Some(HarvestedCookie::OAuth(tok)) if captured_oauth.is_none() => {
                                    captured_oauth = Some(tok);
                                }
                                Some(HarvestedCookie::DataDome(dd))
                                    if captured_datadome.is_none() =>
                                {
                                    captured_datadome = Some(dd);
                                }
                                _ => {}
                            }
                            if captured_oauth.is_some() && captured_datadome.is_some() {
                                break;
                            }
                        }
                    }
                }
            }

            let decision = if let Some(state) = unsafe { state_mut(hwnd) } {
                state.checking_cookies = false;
                if state.closed || state.result.is_some() {
                    CookieCaptureDecision::ContinuePolling
                } else {
                    evaluate_cookie_capture(
                        captured_oauth,
                        captured_datadome,
                        &mut state.oauth_first_seen_at,
                        &mut state.pending_oauth,
                        Instant::now(),
                        DATADOME_GRACE_DEADLINE,
                    )
                }
            } else {
                CookieCaptureDecision::ContinuePolling
            };
            match decision {
                CookieCaptureDecision::Finish(creds) => {
                    finish_with(hwnd, SignInResult::Success(creds));
                }
                CookieCaptureDecision::WaitForDataDome { first_observation } => {
                    if first_observation {
                        unsafe {
                            let _ = SetTimer(
                                hwnd,
                                COOKIE_POLL_TIMER_ID,
                                DATADOME_GRACE_POLL_INTERVAL_MS,
                                None,
                            );
                        }
                    }
                }
                CookieCaptureDecision::ContinuePolling => {}
            }
            Ok(())
        }));

        if unsafe { cookie_mgr.GetCookies(COOKIE_TARGET_URL, &handler) }.is_err() {
            if let Some(state) = unsafe { state_mut(hwnd) } {
                state.checking_cookies = false;
            }
        }
    }

    enum HarvestedCookie {
        OAuth(SecretToken),
        DataDome(SecretToken),
    }

    fn extract_auth_cookie(cookie: &ICoreWebView2Cookie) -> Option<HarvestedCookie> {
        let mut raw_name = windows::core::PWSTR::null();
        unsafe { cookie.Name(&mut raw_name) }.ok()?;
        let name = take_pwstr(raw_name);
        if name != "oauth_token" && name != "datadome" {
            return None;
        }
        let mut raw_domain = windows::core::PWSTR::null();
        unsafe { cookie.Domain(&mut raw_domain) }.ok()?;
        let domain = take_pwstr(raw_domain);
        if !is_soundcloud_cookie_domain(&name, &domain) {
            return None;
        }
        let mut raw_val = windows::core::PWSTR::null();
        unsafe { cookie.Value(&mut raw_val) }.ok()?;
        let val = take_pwstr(raw_val);
        if name == "oauth_token" {
            SecretToken::new(val).map(HarvestedCookie::OAuth)
        } else {
            SecretToken::new_cookie_value(val).map(HarvestedCookie::DataDome)
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SIZE => {
                let ctrl = unsafe { state_mut(hwnd) }.and_then(|s| s.controller.clone());
                if let Some(ctrl) = ctrl {
                    resize_webview_to_client(hwnd, &ctrl);
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    // SAFETY: Windows passes a valid suggested `RECT` pointer in `lparam` for `WM_DPICHANGED`.
                    let rect = unsafe { *suggested };
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            None,
                            rect.left,
                            rect.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                    };
                }
                let ctrl = unsafe { state_mut(hwnd) }.and_then(|s| s.controller.clone());
                if let Some(ctrl) = ctrl {
                    resize_webview_to_client(hwnd, &ctrl);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == COOKIE_POLL_TIMER_ID {
                    trigger_cookie_check(hwnd);
                }
                LRESULT(0)
            }
            WM_AUTH_FINISH => {
                let handles = if let Some(state) = unsafe { state_mut(hwnd) } {
                    if !state.closed {
                        state.closed = true;
                        let _ = unsafe { KillTimer(hwnd, COOKIE_POLL_TIMER_ID) };
                        Some(state.take_webview_handles())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(h) = handles {
                    h.close_and_release();
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let handles = if let Some(state) = unsafe { state_mut(hwnd) } {
                    if !state.closed {
                        state.closed = true;
                        if state.result.is_none() {
                            state.result = Some(SignInResult::Cancelled);
                        }
                        let _ = unsafe { KillTimer(hwnd, COOKIE_POLL_TIMER_ID) };
                        Some(state.take_webview_handles())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(h) = handles {
                    h.close_and_release();
                }
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                let handles = if let Some(state) = unsafe { state_mut(hwnd) } {
                    state.closed = true;
                    let _ = unsafe { KillTimer(hwnd, COOKIE_POLL_TIMER_ID) };
                    Some(state.take_webview_handles())
                } else {
                    None
                };
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                if let Some(h) = handles {
                    h.close_and_release();
                }
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn run_signin_window(user_data_dir: &Path) -> SignInResult {
        if let Err(err) = std::fs::create_dir_all(user_data_dir) {
            return SignInResult::Failed(format!(
                "Không tạo được thư mục dữ liệu WebView2: {err}"
            ));
        }

        // SAFETY: Dedicated STA thread initialized once before any COM/WebView2 calls.
        let co_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if co_hr.is_err() {
            return SignInResult::Failed(format!("CoInitializeEx failed: {co_hr}"));
        }
        let _com_guard = ComInitGuard;

        let hinstance = match unsafe { GetModuleHandleW(None) } {
            Ok(m) => m.into(),
            Err(err) => return SignInResult::Failed(format!("GetModuleHandleW failed: {err}")),
        };

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        let atom = unsafe { RegisterClassW(&wc) };
        if atom == 0 {
            let err = windows::core::Error::from_win32();
            if err.code() != ERROR_CLASS_ALREADY_EXISTS.into() {
                return SignInResult::Failed(format!("RegisterClassW failed: {err}"));
            }
        }

        let mut work_area = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;

        let mut cursor = POINT::default();
        let _ = unsafe { GetCursorPos(&mut cursor) };
        let hmon = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY) };
        let mut mon_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !hmon.is_invalid() && unsafe { GetMonitorInfoW(hmon, &mut mon_info) }.as_bool() {
            work_area = mon_info.rcWork;
            let mut mx = 96u32;
            let mut my = 96u32;
            if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut mx, &mut my) }.is_ok() {
                dpi_x = mx;
                dpi_y = my;
            }
        } else {
            let _ = unsafe {
                SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some((&raw mut work_area).cast::<c_void>()),
                    Default::default(),
                )
            };
        }

        let (x, y, popup_w, popup_h) = compute_signin_popup_bounds(
            work_area.left,
            work_area.top,
            work_area.right,
            work_area.bottom,
            dpi_x,
            dpi_y,
        );

        let hwnd = match unsafe {
            CreateWindowExW(
                Default::default(),
                WINDOW_CLASS,
                WINDOW_TITLE,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                y,
                popup_w,
                popup_h,
                None,
                None,
                hinstance,
                None,
            )
        } {
            Ok(h) => h,
            Err(err) => return SignInResult::Failed(format!("CreateWindowExW failed: {err}")),
        };

        let state_ptr = Box::into_raw(Box::new(AuthWindowState::default()));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
        }

        let user_data_wide = to_wide_null(&user_data_dir.to_string_lossy());
        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |hr, env_opt| {
                let (Ok(()), Some(env)) = (&hr, env_opt) else {
                    warn!("WebView2 environment creation failed: {hr:?}");
                    finish_with(
                        hwnd,
                        SignInResult::Unavailable(
                            "Không tìm thấy Microsoft Edge WebView2 Runtime. Hãy dùng mục 'Nhập oauth_token thủ công'."
                                .to_string(),
                        ),
                    );
                    return Ok(());
                };
                let still_open = if let Some(state) = unsafe { state_mut(hwnd) } {
                    if state.closed {
                        false
                    } else {
                        state.environment = Some(env.clone());
                        true
                    }
                } else {
                    false
                };
                if !still_open {
                    return Ok(());
                }

                let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |ctrl_hr, ctrl_opt| {
                        let (Ok(()), Some(ctrl)) = (&ctrl_hr, ctrl_opt) else {
                            warn!("WebView2 controller creation failed: {ctrl_hr:?}");
                            finish_with(
                                hwnd,
                                SignInResult::Unavailable(
                                    "Không khởi tạo được WebView2 Controller. Hãy dùng mục 'Nhập oauth_token thủ công'."
                                        .to_string(),
                                ),
                            );
                            return Ok(());
                        };
                        if !unsafe { state_mut(hwnd) }.is_some_and(|s| !s.closed) {
                            let _ = unsafe { ctrl.Close() };
                            return Ok(());
                        }
                        let wv = match unsafe { ctrl.CoreWebView2() } {
                            Ok(w) => w,
                            Err(err) => {
                                let _ = unsafe { ctrl.Close() };
                                finish_with(
                                    hwnd,
                                    SignInResult::Failed(format!("CoreWebView2 failed: {err}")),
                                );
                                return Ok(());
                            }
                        };

                        resize_webview_to_client(hwnd, &ctrl);
                        let _ = unsafe { ctrl.SetIsVisible(true) };

                        let mut nav_token = windows::Win32::System::WinRT::EventRegistrationToken::default();
                        let nav_handler =
                            NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                                trigger_cookie_check(hwnd);
                                Ok(())
                            }));
                        let _ = unsafe { wv.add_NavigationCompleted(&nav_handler, &mut nav_token) };

                        let mut source_token = windows::Win32::System::WinRT::EventRegistrationToken::default();
                        let src_handler =
                            SourceChangedEventHandler::create(Box::new(move |_, _| {
                                trigger_cookie_check(hwnd);
                                Ok(())
                            }));
                        let _ = unsafe { wv.add_SourceChanged(&src_handler, &mut source_token) };

                        let attached = if let Some(state) = unsafe { state_mut(hwnd) } {
                            if state.closed {
                                false
                            } else {
                                state.controller = Some(ctrl.clone());
                                state.webview = Some(wv.clone());
                                state.nav_token = nav_token.value;
                                state.source_token = source_token.value;
                                true
                            }
                        } else {
                            false
                        };
                        if !attached {
                            WebViewHandles {
                                webview: Some(wv),
                                controller: Some(ctrl),
                                environment: None,
                                nav_token: nav_token.value,
                                source_token: source_token.value,
                            }
                            .close_and_release();
                            return Ok(());
                        }

                        unsafe {
                            let _ = SetTimer(
                                hwnd,
                                COOKIE_POLL_TIMER_ID,
                                COOKIE_POLL_INTERVAL_MS,
                                None,
                            );
                        }
                        if let Ok(settings) = unsafe { wv.Settings() } {
                            if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
                                let ua_wide = to_wide_null(crate::sc_api::USER_AGENT);
                                if let Err(err) =
                                    unsafe { settings2.SetUserAgent(PCWSTR(ua_wide.as_ptr())) }
                                {
                                    warn!("WebView2 SetUserAgent failed: {err}");
                                }
                            }
                        }
                        if let Err(err) = unsafe { wv.Navigate(SIGNIN_URL) } {
                            finish_with(
                                hwnd,
                                SignInResult::Failed(format!("Không mở được trang đăng nhập: {err}")),
                            );
                        }
                        Ok(())
                    },
                ));

                if let Err(err) = unsafe { env.CreateCoreWebView2Controller(hwnd, &ctrl_handler) } {
                    finish_with(
                        hwnd,
                        SignInResult::Failed(format!(
                            "CreateCoreWebView2Controller failed: {err}"
                        )),
                    );
                }
                Ok(())
            },
        ));

        if let Err(err) = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(user_data_wide.as_ptr()),
                None,
                &env_handler,
            )
        } {
            warn!("CreateCoreWebView2EnvironmentWithOptions error: {err}");
            finish_with(
                hwnd,
                SignInResult::Unavailable(
                    "Không tìm thấy Microsoft Edge WebView2 Runtime. Hãy dùng mục 'Nhập oauth_token thủ công'."
                        .to_string(),
                ),
            );
        }

        let mut msg = MSG::default();
        loop {
            let status = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0).0 };
            if status <= 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // Reclaim and drop all COM objects BEFORE `_com_guard` runs `CoUninitialize`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        let mut owned = unsafe { Box::from_raw(state_ptr) };
        owned.take_webview_handles().close_and_release();
        owned.result.take().unwrap_or(SignInResult::Cancelled)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        CookieCaptureDecision, DATADOME_GRACE_DEADLINE, compute_signin_popup_bounds,
        evaluate_cookie_capture, is_soundcloud_cookie_domain,
    };
    use crate::auth::SecretToken;

    #[test]
    fn soundcloud_cookie_domain_filter_allows_root_and_api_v2_for_datadome() {
        assert!(is_soundcloud_cookie_domain("oauth_token", "soundcloud.com"));
        assert!(is_soundcloud_cookie_domain("oauth_token", ".soundcloud.com"));
        assert!(is_soundcloud_cookie_domain("oauth_token", " .SoundCloud.COM "));
        assert!(!is_soundcloud_cookie_domain(
            "oauth_token",
            "api-v2.soundcloud.com"
        ));
        assert!(!is_soundcloud_cookie_domain(
            "oauth_token",
            ".api-v2.soundcloud.com"
        ));
        assert!(!is_soundcloud_cookie_domain("oauth_token", "..soundcloud.com"));
        assert!(!is_soundcloud_cookie_domain("oauth_token", "api.soundcloud.com"));
        assert!(!is_soundcloud_cookie_domain("oauth_token", "evil-soundcloud.com"));
        assert!(!is_soundcloud_cookie_domain("oauth_token", "example.com"));
        assert!(!is_soundcloud_cookie_domain("oauth_token", ""));

        assert!(is_soundcloud_cookie_domain("datadome", "soundcloud.com"));
        assert!(is_soundcloud_cookie_domain("datadome", ".soundcloud.com"));
        assert!(is_soundcloud_cookie_domain("datadome", "api-v2.soundcloud.com"));
        assert!(is_soundcloud_cookie_domain("datadome", ".api-v2.soundcloud.com"));
        assert!(is_soundcloud_cookie_domain(
            "datadome",
            " .API-V2.SoundCloud.COM "
        ));
        assert!(!is_soundcloud_cookie_domain(
            "datadome",
            "..api-v2.soundcloud.com"
        ));
        assert!(!is_soundcloud_cookie_domain("datadome", "api.soundcloud.com"));
        assert!(!is_soundcloud_cookie_domain("datadome", "evil-soundcloud.com"));
        assert!(!is_soundcloud_cookie_domain("datadome", "example.com"));
        assert!(!is_soundcloud_cookie_domain("datadome", ""));
    }

    #[test]
    fn oauth_ready_grace_wait_captures_delayed_datadome_or_falls_back_after_deadline() {
        let t0 = Instant::now();
        let oauth = || SecretToken::new("oauth-token-123").expect("oauth");
        let dd = || SecretToken::new_cookie_value("dd~cookie_val").expect("dd");

        // 1. Neither cookie yet -> keep polling without starting grace timer.
        let mut first_seen = None;
        let mut pending = None;
        assert!(matches!(
            evaluate_cookie_capture(
                None,
                None,
                &mut first_seen,
                &mut pending,
                t0,
                DATADOME_GRACE_DEADLINE,
            ),
            CookieCaptureDecision::ContinuePolling
        ));
        assert!(first_seen.is_none());

        // 2. Both cookies already present -> finish immediately with both.
        let mut first_seen = None;
        let mut pending = None;
        match evaluate_cookie_capture(
            Some(oauth()),
            Some(dd()),
            &mut first_seen,
            &mut pending,
            t0,
            DATADOME_GRACE_DEADLINE,
        ) {
            CookieCaptureDecision::Finish(creds) => {
                assert_eq!(creds.oauth_token.as_str(), "oauth-token-123");
                assert_eq!(
                    creds.datadome.as_ref().map(SecretToken::as_str),
                    Some("dd~cookie_val")
                );
            }
            other => panic!("expected immediate Finish, got {other:?}"),
        }

        // 3. oauth_token arrives first -> wait during grace window, finish immediately when datadome appears.
        let mut first_seen = None;
        let mut pending = None;
        assert!(matches!(
            evaluate_cookie_capture(
                Some(oauth()),
                None,
                &mut first_seen,
                &mut pending,
                t0,
                DATADOME_GRACE_DEADLINE,
            ),
            CookieCaptureDecision::WaitForDataDome {
                first_observation: true
            }
        ));
        assert_eq!(first_seen, Some(t0));

        assert!(matches!(
            evaluate_cookie_capture(
                Some(oauth()),
                None,
                &mut first_seen,
                &mut pending,
                t0 + Duration::from_millis(1400),
                DATADOME_GRACE_DEADLINE,
            ),
            CookieCaptureDecision::WaitForDataDome {
                first_observation: false
            }
        ));

        match evaluate_cookie_capture(
            Some(oauth()),
            Some(dd()),
            &mut first_seen,
            &mut pending,
            t0 + Duration::from_millis(1750),
            DATADOME_GRACE_DEADLINE,
        ) {
            CookieCaptureDecision::Finish(creds) => {
                assert_eq!(creds.oauth_token.as_str(), "oauth-token-123");
                assert_eq!(
                    creds.datadome.as_ref().map(SecretToken::as_str),
                    Some("dd~cookie_val")
                );
            }
            other => panic!("expected Finish once datadome arrived, got {other:?}"),
        }

        // 4. datadome never arrives -> keep waiting until 5s deadline, then fall back cleanly with None.
        let mut first_seen = None;
        let mut pending = None;
        assert!(matches!(
            evaluate_cookie_capture(
                Some(oauth()),
                None,
                &mut first_seen,
                &mut pending,
                t0,
                DATADOME_GRACE_DEADLINE,
            ),
            CookieCaptureDecision::WaitForDataDome {
                first_observation: true
            }
        ));
        assert!(matches!(
            evaluate_cookie_capture(
                Some(oauth()),
                None,
                &mut first_seen,
                &mut pending,
                t0 + Duration::from_millis(4999),
                DATADOME_GRACE_DEADLINE,
            ),
            CookieCaptureDecision::WaitForDataDome {
                first_observation: false
            }
        ));
        match evaluate_cookie_capture(
            Some(oauth()),
            None,
            &mut first_seen,
            &mut pending,
            t0 + DATADOME_GRACE_DEADLINE,
            DATADOME_GRACE_DEADLINE,
        ) {
            CookieCaptureDecision::Finish(creds) => {
                assert_eq!(creds.oauth_token.as_str(), "oauth-token-123");
                assert!(creds.datadome.is_none());
            }
            other => panic!("expected fallback Finish after deadline, got {other:?}"),
        }
    }

    #[test]
    fn signin_popup_bounds_are_1024x760_dpi_scaled_centered_and_clamped() {
        // 100% DPI (96) on 1920x1040 work area -> exact 1024x760 centered.
        let (x, y, w, h) = compute_signin_popup_bounds(0, 0, 1920, 1040, 96, 96);
        assert_eq!((w, h), (1024, 760));
        assert_eq!(x, (1920 - 1024) / 2);
        assert_eq!(y, (1040 - 760) / 2);

        // 125% DPI (120) on 2560x1400 work area -> 1280x950 centered.
        let (x2, y2, w2, h2) = compute_signin_popup_bounds(0, 0, 2560, 1400, 120, 120);
        assert_eq!((w2, h2), (1280, 950));
        assert_eq!(x2, (2560 - 1280) / 2);
        assert_eq!(y2, (1400 - 950) / 2);

        // Small screen clamping (1366x728 @ 125% DPI) never overflows work area.
        let (x3, y3, w3, h3) = compute_signin_popup_bounds(0, 0, 1366, 728, 120, 120);
        assert_eq!((w3, h3), (1280, 728));
        assert_eq!(x3, (1366 - 1280) / 2);
        assert_eq!(y3, 0);
    }
}
