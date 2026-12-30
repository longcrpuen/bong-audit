//! Native Windows System Tray controller (`Shell_NotifyIconW` + `TrackPopupMenuEx`).
//! Zero external tray crates; subclasses the main top-level `HWND` so `TaskbarCreated`
//! broadcasts automatically restore the tray icon if `explorer.exe` restarts.

use bong::config::AppLanguage;

use crate::ui::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCmd {
    ToggleShow,
    ToggleMiniPlayer,
    PlayPause,
    Prev,
    Next,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub visible: bool,
    pub mini_player: bool,
    pub is_playing: bool,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub lang: AppLanguage,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            visible: true,
            mini_player: false,
            is_playing: false,
            track_title: None,
            track_artist: None,
            lang: AppLanguage::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuLabels {
    pub header: String,
    pub show_hide: &'static str,
    pub mini_toggle: &'static str,
    pub play_pause: &'static str,
    pub prev: &'static str,
    pub next: &'static str,
    pub quit: &'static str,
}

pub const CMD_TOGGLE_SHOW: u32 = 1;
pub const CMD_TOGGLE_MINI: u32 = 2;
pub const CMD_PLAY_PAUSE: u32 = 3;
pub const CMD_PREV: u32 = 4;
pub const CMD_NEXT: u32 = 5;
pub const CMD_QUIT: u32 = 6;

pub fn map_menu_cmd_id(id: u32) -> Option<TrayCmd> {
    match id {
        CMD_TOGGLE_SHOW => Some(TrayCmd::ToggleShow),
        CMD_TOGGLE_MINI => Some(TrayCmd::ToggleMiniPlayer),
        CMD_PLAY_PAUSE => Some(TrayCmd::PlayPause),
        CMD_PREV => Some(TrayCmd::Prev),
        CMD_NEXT => Some(TrayCmd::Next),
        CMD_QUIT => Some(TrayCmd::Quit),
        _ => None,
    }
}

pub fn format_tray_tooltip(title: Option<&str>, artist: Option<&str>) -> String {
    let title = title.map(str::trim).filter(|s| !s.is_empty());
    let artist = artist.map(str::trim).filter(|s| !s.is_empty());
    match (title, artist) {
        (Some(t), Some(a)) => format!("Bông — {t} · {a}"),
        (Some(t), None) => format!("Bông — {t}"),
        (None, _) => "Bông".to_string(),
    }
}

/// Encodes `tip` into Win32 `NOTIFYICONDATAW.szTip` (`[u16; 128]`), truncating cleanly at whole
/// Unicode scalar boundaries with `'…'` if it exceeds 127 UTF-16 code units, always NUL-terminated.
pub fn encode_tray_tip_utf16(tip: &str) -> [u16; 128] {
    const MAX_UNITS: usize = 127;
    let mut buf = [0u16; 128];
    let total_units: usize = tip.chars().map(char::len_utf16).sum();
    if total_units <= MAX_UNITS {
        for (i, u) in tip.encode_utf16().enumerate() {
            buf[i] = u;
        }
        return buf;
    }

    // Reserve 1 UTF-16 code unit for `'…'` (U+2026).
    let mut used = 0usize;
    for ch in tip.chars() {
        let len = ch.len_utf16();
        if used + len > MAX_UNITS - 1 {
            break;
        }
        let mut tmp = [0u16; 2];
        for &u in ch.encode_utf16(&mut tmp).iter() {
            buf[used] = u;
            used += 1;
        }
    }
    buf[used] = 0x2026; // '…'
    buf
}

fn truncate_chars_with_ellipsis(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

pub fn build_tray_menu_labels(state: &TrayState) -> TrayMenuLabels {
    let title = state
        .track_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let artist = state
        .track_artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_header = match (title, artist) {
        (Some(t), Some(a)) => format!("{t} — {a}"),
        (Some(t), None) => t.to_string(),
        (None, _) => "Bông".to_string(),
    };
    let lang = state.lang;
    TrayMenuLabels {
        header: truncate_chars_with_ellipsis(&raw_header, 64),
        show_hide: if state.visible {
            tr(lang, "Ẩn Bông", "Hide Bông")
        } else {
            tr(lang, "Hiện Bông", "Show Bông")
        },
        mini_toggle: if state.mini_player {
            tr(lang, "Cửa sổ đầy đủ", "Full Window")
        } else {
            "Mini Player"
        },
        play_pause: if state.is_playing {
            tr(lang, "Tạm dừng", "Pause")
        } else {
            tr(lang, "Phát", "Play")
        },
        prev: tr(lang, "Bài trước", "Previous"),
        next: tr(lang, "Bài tiếp theo", "Next"),
        quit: tr(lang, "Thoát", "Quit"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayRegistrationState {
    /// Initial `NIM_ADD` failed or Explorer restarted; subclass stays active waiting for `TaskbarCreated`.
    AwaitingTaskbar,
    /// Icon is currently registered with the Windows Shell notification area.
    Registered,
    /// Permanently torn down (`WM_NCDESTROY` or `Drop`).
    Destroyed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayTooltipOp {
    /// Icon is registered; issue `NIM_MODIFY` (with one `NIM_ADD` fallback if Shell dropped it).
    Modify,
    /// Icon is unregistered or torn down; only cache the latest tooltip for future `TaskbarCreated`.
    CacheOnly,
}

impl TrayRegistrationState {
    pub(crate) fn from_initial_add(add_succeeded: bool) -> Self {
        if add_succeeded {
            Self::Registered
        } else {
            Self::AwaitingTaskbar
        }
    }

    pub(crate) fn should_keep_subclass(self) -> bool {
        !matches!(self, Self::Destroyed)
    }

    pub(crate) fn on_taskbar_created(self, readd_succeeded: bool) -> Self {
        if matches!(self, Self::Destroyed) {
            return Self::Destroyed;
        }
        if readd_succeeded {
            Self::Registered
        } else {
            Self::AwaitingTaskbar
        }
    }

    pub(crate) fn tooltip_op(self) -> TrayTooltipOp {
        match self {
            Self::Registered => TrayTooltipOp::Modify,
            Self::AwaitingTaskbar | Self::Destroyed => TrayTooltipOp::CacheOnly,
        }
    }

    pub(crate) fn on_modify_result(
        self,
        modify_succeeded: bool,
        fallback_add_succeeded: bool,
    ) -> Self {
        if matches!(self, Self::Destroyed) {
            return Self::Destroyed;
        }
        if modify_succeeded || fallback_add_succeeded {
            Self::Registered
        } else {
            Self::AwaitingTaskbar
        }
    }

    pub(crate) fn needs_delete_on_teardown(self) -> bool {
        matches!(self, Self::Registered)
    }

    pub(crate) fn on_destroy(self) -> Self {
        Self::Destroyed
    }
}

#[cfg(windows)]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::rc::Rc;
    use std::sync::Arc;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::Shell::{
        DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, DestroyIcon, DestroyMenu,
        GetCursorPos, HICON, HMENU, MF_DISABLED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSGFLT_ALLOW,
        PostMessageW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow,
        TPM_NONOTIFY,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP,
        WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
    };
    use windows::core::{PCWSTR, w};

    use super::{
        CMD_NEXT, CMD_PLAY_PAUSE, CMD_PREV, CMD_QUIT, CMD_TOGGLE_MINI, CMD_TOGGLE_SHOW, TrayCmd,
        TrayRegistrationState, TrayState, TrayTooltipOp, build_tray_menu_labels,
        encode_tray_tip_utf16, format_tray_tooltip, map_menu_cmd_id,
    };

    const WM_TRAY_CALLBACK: u32 = WM_APP + 0x42;
    const TRAY_UID: u32 = 1;
    /// Distinct from `ThumbBarHandle` (`0x626F_7462`) and `FramelessWindowHandle` (`0x626F_7766`).
    const TRAY_SUBCLASS_ID: usize = 0x626F_7472;

    struct Hook {
        on_cmd: Arc<dyn Fn(TrayCmd) + Send + Sync>,
        taskbar_created: u32,
        hicon: HICON,
        state: Rc<RefCell<TrayState>>,
        last_tip: Rc<RefCell<String>>,
        reg_state: Rc<Cell<TrayRegistrationState>>,
        detached: Rc<Cell<bool>>,
    }

    pub struct TrayHandle {
        hwnd: HWND,
        hicon: HICON,
        state: Rc<RefCell<TrayState>>,
        last_tip: Rc<RefCell<String>>,
        reg_state: Rc<Cell<TrayRegistrationState>>,
        detached: Rc<Cell<bool>>,
        hook_ptr: *mut Hook,
    }

    fn make_nid(hwnd: HWND, hicon: HICON, tip: &str) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: hicon,
            szTip: encode_tray_tip_utf16(tip),
            ..Default::default()
        }
    }

    fn delete_tray_icon(hwnd: HWND, reg_state: &Cell<TrayRegistrationState>) {
        let cur = reg_state.get();
        if cur.needs_delete_on_teardown() {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            // SAFETY: `nid` identifies our registered tray icon on `hwnd`.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
        reg_state.set(cur.on_destroy());
    }

    fn utf16_nul(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn show_context_menu(hwnd: HWND, state: &TrayState, on_cmd: &dyn Fn(TrayCmd)) {
        let labels = build_tray_menu_labels(state);
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };

        let header_w = utf16_nul(&labels.header);
        let show_w = utf16_nul(labels.show_hide);
        let mini_w = utf16_nul(labels.mini_toggle);
        let play_w = utf16_nul(labels.play_pause);
        let prev_w = utf16_nul(labels.prev);
        let next_w = utf16_nul(labels.next);
        let quit_w = utf16_nul(labels.quit);

        // SAFETY: `menu` is a live `HMENU` destroyed below; all string slices are NUL-terminated UTF-16.
        unsafe {
            let _ = AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED | MF_DISABLED,
                0,
                PCWSTR(header_w.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TOGGLE_SHOW as usize,
                PCWSTR(show_w.as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TOGGLE_MINI as usize,
                PCWSTR(mini_w.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_PLAY_PAUSE as usize,
                PCWSTR(play_w.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_STRING, CMD_PREV as usize, PCWSTR(prev_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_NEXT as usize, PCWSTR(next_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT as usize, PCWSTR(quit_w.as_ptr()));

            // Standard Win32 requirement so clicking outside the popup dismisses it cleanly.
            let _ = SetForegroundWindow(hwnd);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let cmd_id = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
                pt.x,
                pt.y,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(HMENU(menu.0));

            if cmd_id.0 > 0 {
                if let Some(cmd) = map_menu_cmd_id(cmd_id.0 as u32) {
                    on_cmd(cmd);
                }
            }
        }
    }

    unsafe extern "system" fn tray_subclass(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _id: usize,
        data: usize,
    ) -> LRESULT {
        let hook = unsafe { &*(data as *const Hook) };
        if msg == WM_NCDESTROY {
            delete_tray_icon(hwnd, &hook.reg_state);
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(tray_subclass), TRAY_SUBCLASS_ID) };
            hook.detached.set(true);
            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
        }

        if hook.taskbar_created != 0 && msg == hook.taskbar_created {
            let tip = hook
                .last_tip
                .try_borrow()
                .map(|s| s.clone())
                .unwrap_or_else(|_| "Bông".to_string());
            let nid = make_nid(hwnd, hook.hicon, &tip);
            // SAFETY: Explorer restarted (or became ready after startup) and broadcast `TaskbarCreated`.
            let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
            let prev = hook.reg_state.get();
            let next = prev.on_taskbar_created(added);
            hook.reg_state.set(next);
            if !added {
                tracing::warn!("Shell_NotifyIconW(NIM_ADD) on TaskbarCreated failed; awaiting next broadcast");
            }
            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
        }

        if msg == WM_TRAY_CALLBACK {
            let ev = (lp.0 as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP {
                let on_cmd = Arc::clone(&hook.on_cmd);
                on_cmd(TrayCmd::ToggleShow);
                return LRESULT(0);
            }
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                // Clone `on_cmd` before `TrackPopupMenuEx`'s nested modal loop so `TrayHandle::drop`
                // cannot free `Hook` underneath an active borrow if the window closes mid-menu.
                let on_cmd = Arc::clone(&hook.on_cmd);
                let snapshot = hook
                    .state
                    .try_borrow()
                    .map(|s| s.clone())
                    .unwrap_or_default();
                unsafe {
                    show_context_menu(hwnd, &snapshot, &*on_cmd);
                }
                return LRESULT(0);
            }
        }

        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    impl TrayHandle {
        pub fn install(
            hwnd: *mut c_void,
            initial: TrayState,
            on_cmd: Arc<dyn Fn(TrayCmd) + Send + Sync>,
        ) -> Option<Self> {
            let hwnd = HWND(hwnd);
            // SAFETY: `hwnd` is a live top-level Win32 window created on the current UI thread.
            unsafe {
                let dpi = GetDpiForWindow(hwnd);
                let px = GetSystemMetricsForDpi(SM_CXSMICON, dpi)
                    .max(GetSystemMetricsForDpi(SM_CYSMICON, dpi))
                    .max(16);
                let hicon = crate::smtc_identity::create_app_hicon(px)?;

                let tip = format_tray_tooltip(
                    initial.track_title.as_deref(),
                    initial.track_artist.as_deref(),
                );
                let nid = make_nid(hwnd, hicon, &tip);
                let initial_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
                let initial_reg = TrayRegistrationState::from_initial_add(initial_added);
                if !initial_added {
                    tracing::warn!(
                        "Shell_NotifyIconW(NIM_ADD) failed; keeping TaskbarCreated subclass active for automatic recovery"
                    );
                }

                let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
                if taskbar_created != 0 {
                    let _ = ChangeWindowMessageFilterEx(
                        hwnd,
                        taskbar_created,
                        MSGFLT_ALLOW,
                        None,
                    );
                }

                let state = Rc::new(RefCell::new(initial));
                let last_tip = Rc::new(RefCell::new(tip));
                let reg_state = Rc::new(Cell::new(initial_reg));
                let detached = Rc::new(Cell::new(false));
                let hook_ptr = Box::into_raw(Box::new(Hook {
                    on_cmd,
                    taskbar_created,
                    hicon,
                    state: Rc::clone(&state),
                    last_tip: Rc::clone(&last_tip),
                    reg_state: Rc::clone(&reg_state),
                    detached: Rc::clone(&detached),
                }));

                if !initial_reg.should_keep_subclass()
                    || !SetWindowSubclass(
                        hwnd,
                        Some(tray_subclass),
                        TRAY_SUBCLASS_ID,
                        hook_ptr as usize,
                    )
                    .as_bool()
                {
                    tracing::warn!("SetWindowSubclass for system tray failed");
                    delete_tray_icon(hwnd, &reg_state);
                    let _ = Box::from_raw(hook_ptr);
                    let _ = DestroyIcon(hicon);
                    return None;
                }

                Some(Self {
                    hwnd,
                    hicon,
                    state,
                    last_tip,
                    reg_state,
                    detached,
                    hook_ptr,
                })
            }
        }

        pub fn update(&self, next: TrayState) {
            let new_tip = format_tray_tooltip(
                next.track_title.as_deref(),
                next.track_artist.as_deref(),
            );
            if let Ok(mut guard) = self.state.try_borrow_mut() {
                *guard = next;
            }
            let tip_changed = self
                .last_tip
                .try_borrow()
                .map(|prev| *prev != new_tip)
                .unwrap_or(true);
            if tip_changed {
                if let Ok(mut guard) = self.last_tip.try_borrow_mut() {
                    *guard = new_tip.clone();
                }
                let cur = self.reg_state.get();
                if cur.tooltip_op() == TrayTooltipOp::Modify {
                    let nid = make_nid(self.hwnd, self.hicon, &new_tip);
                    // SAFETY: `self.hwnd` and `self.hicon` are alive while `TrayHandle` exists.
                    let modified = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool();
                    let fallback_added = if modified {
                        false
                    } else {
                        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool()
                    };
                    self.reg_state
                        .set(cur.on_modify_result(modified, fallback_added));
                }
            }
        }
    }

    impl Drop for TrayHandle {
        fn drop(&mut self) {
            delete_tray_icon(self.hwnd, &self.reg_state);
            if !self.detached.get() {
                // SAFETY: Detaches our subclass while `self.hwnd` is still alive, before freeing `hook_ptr`.
                unsafe {
                    let _ = RemoveWindowSubclass(self.hwnd, Some(tray_subclass), TRAY_SUBCLASS_ID);
                }
                self.detached.set(true);
            }
            // SAFETY: `hook_ptr` was allocated via `Box::into_raw` and subclass is now detached.
            unsafe {
                let _ = Box::from_raw(self.hook_ptr);
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

#[cfg(windows)]
pub use imp::TrayHandle;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_formats_idle_and_active_and_truncates_vietnamese_utf16_safely() {
        assert_eq!(format_tray_tooltip(None, None), "Bông");
        assert_eq!(format_tray_tooltip(Some("   "), Some("Artist")), "Bông");
        assert_eq!(
            format_tray_tooltip(Some("Nàng Thơ"), Some("Hoàng Dũng")),
            "Bông — Nàng Thơ · Hoàng Dũng"
        );
        assert_eq!(format_tray_tooltip(Some("Solo"), None), "Bông — Solo");

        // Short Vietnamese string fits verbatim with NUL termination.
        let short = encode_tray_tip_utf16("Bông — Đêm Nằm Mơ Phố · Thùy Chi");
        let end = short.iter().position(|&u| u == 0).expect("NUL terminator");
        assert_eq!(
            String::from_utf16(&short[..end]).unwrap(),
            "Bông — Đêm Nằm Mơ Phố · Thùy Chi"
        );

        // Long string with multi-byte Vietnamese + surrogate-pair emoji never splits a surrogate.
        let long = format!(
            "Bông — {} 🎵🎶🎧",
            "Ánh Trăng Nói Hộ Lòng Tôi ".repeat(8)
        );
        let encoded = encode_tray_tip_utf16(&long);
        assert_eq!(encoded[127], 0, "final byte/unit must stay NUL");
        let end = encoded.iter().position(|&u| u == 0).expect("NUL terminator");
        assert!(end <= 127);
        let decoded = String::from_utf16(&encoded[..end]).expect("valid UTF-16 without unpaired surrogates");
        assert!(decoded.ends_with('…'));

        // Exact boundary where a 2-unit emoji sits at unit 126..128 must drop the emoji cleanly.
        let boundary = format!("{}🎵", "a".repeat(126));
        let enc_boundary = encode_tray_tip_utf16(&boundary);
        let end_b = enc_boundary.iter().position(|&u| u == 0).unwrap();
        let dec_b = String::from_utf16(&enc_boundary[..end_b]).expect("valid UTF-16");
        assert_eq!(dec_b, format!("{}…", "a".repeat(126)));
    }

    #[test]
    fn menu_labels_localize_vi_and_en_across_visibility_mini_and_playback_states() {
        let vi_playing_visible = TrayState {
            visible: true,
            mini_player: false,
            is_playing: true,
            track_title: Some("Hãy Trao Cho Anh".into()),
            track_artist: Some("Sơn Tùng M-TP".into()),
            lang: AppLanguage::Vi,
        };
        let labels_vi = build_tray_menu_labels(&vi_playing_visible);
        assert_eq!(labels_vi.header, "Hãy Trao Cho Anh — Sơn Tùng M-TP");
        assert_eq!(labels_vi.show_hide, "Ẩn Bông");
        assert_eq!(labels_vi.mini_toggle, "Mini Player");
        assert_eq!(labels_vi.play_pause, "Tạm dừng");
        assert_eq!(labels_vi.prev, "Bài trước");
        assert_eq!(labels_vi.next, "Bài tiếp theo");
        assert_eq!(labels_vi.quit, "Thoát");

        let en_paused_hidden_mini = TrayState {
            visible: false,
            mini_player: true,
            is_playing: false,
            track_title: None,
            track_artist: None,
            lang: AppLanguage::En,
        };
        let labels_en = build_tray_menu_labels(&en_paused_hidden_mini);
        assert_eq!(labels_en.header, "Bông");
        assert_eq!(labels_en.show_hide, "Show Bông");
        assert_eq!(labels_en.mini_toggle, "Full Window");
        assert_eq!(labels_en.play_pause, "Play");
        assert_eq!(labels_en.prev, "Previous");
        assert_eq!(labels_en.next, "Next");
        assert_eq!(labels_en.quit, "Quit");
    }

    #[test]
    fn map_menu_cmd_id_dispatches_all_six_tray_commands() {
        assert_eq!(map_menu_cmd_id(CMD_TOGGLE_SHOW), Some(TrayCmd::ToggleShow));
        assert_eq!(map_menu_cmd_id(CMD_TOGGLE_MINI), Some(TrayCmd::ToggleMiniPlayer));
        assert_eq!(map_menu_cmd_id(CMD_PLAY_PAUSE), Some(TrayCmd::PlayPause));
        assert_eq!(map_menu_cmd_id(CMD_PREV), Some(TrayCmd::Prev));
        assert_eq!(map_menu_cmd_id(CMD_NEXT), Some(TrayCmd::Next));
        assert_eq!(map_menu_cmd_id(CMD_QUIT), Some(TrayCmd::Quit));
        assert_eq!(map_menu_cmd_id(0), None);
        assert_eq!(map_menu_cmd_id(999), None);
    }

    #[test]
    fn tray_registration_keeps_subclass_on_initial_nim_add_failure_and_recovers_on_taskbar_created() {
        // Initial NIM_ADD fails (e.g., Explorer restarting at startup): subclass MUST stay active.
        let mut reg = TrayRegistrationState::from_initial_add(false);
        assert_eq!(reg, TrayRegistrationState::AwaitingTaskbar);
        assert!(reg.should_keep_subclass());
        assert_eq!(reg.tooltip_op(), TrayTooltipOp::CacheOnly);
        assert!(!reg.needs_delete_on_teardown());

        // First TaskbarCreated arrives too early and NIM_ADD fails -> remain awaiting.
        reg = reg.on_taskbar_created(false);
        assert_eq!(reg, TrayRegistrationState::AwaitingTaskbar);
        assert!(reg.should_keep_subclass());

        // Explorer finishes restarting and TaskbarCreated succeeds -> Registered.
        reg = reg.on_taskbar_created(true);
        assert_eq!(reg, TrayRegistrationState::Registered);
        assert_eq!(reg.tooltip_op(), TrayTooltipOp::Modify);
        assert!(reg.needs_delete_on_teardown());

        // Live tooltip update: NIM_MODIFY fails, fallback NIM_ADD succeeds -> stays Registered.
        reg = reg.on_modify_result(false, true);
        assert_eq!(reg, TrayRegistrationState::Registered);

        // Explorer crashes: both NIM_MODIFY and fallback NIM_ADD fail -> AwaitingTaskbar.
        reg = reg.on_modify_result(false, false);
        assert_eq!(reg, TrayRegistrationState::AwaitingTaskbar);
        assert!(reg.should_keep_subclass());
        assert_eq!(reg.tooltip_op(), TrayTooltipOp::CacheOnly);

        // Subsequent TaskbarCreated restores the icon again.
        reg = reg.on_taskbar_created(true);
        assert_eq!(reg, TrayRegistrationState::Registered);

        // Explorer restart while Registered where re-add fails drops back to AwaitingTaskbar.
        reg = reg.on_taskbar_created(false);
        assert_eq!(reg, TrayRegistrationState::AwaitingTaskbar);

        // Teardown is terminal: TaskbarCreated cannot revive a destroyed handle.
        reg = reg.on_destroy();
        assert_eq!(reg, TrayRegistrationState::Destroyed);
        assert!(!reg.should_keep_subclass());
        assert!(!reg.needs_delete_on_teardown());
        assert_eq!(reg.tooltip_op(), TrayTooltipOp::CacheOnly);
        assert_eq!(reg.on_taskbar_created(true), TrayRegistrationState::Destroyed);
        assert_eq!(reg.on_modify_result(true, true), TrayRegistrationState::Destroyed);
    }
}
