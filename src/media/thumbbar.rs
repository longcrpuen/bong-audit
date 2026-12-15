//! Previous / play-pause / next buttons on the Windows taskbar thumbnail (`ITaskbarList3`).
//! Clicks arrive as `WM_COMMAND` (`THBN_CLICKED`) on the app window, which a Win32 window
//! subclass translates into the same `MediaControlEvent`s handled by SMTC / media keys.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;
use std::rc::Rc;
use std::sync::Arc;

use souvlaki::MediaControlEvent;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HDC,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS, THB_ICON,
    THB_TOOLTIP, THBF_ENABLED, THBF_HIDDEN, THBN_CLICKED, THUMBBUTTON, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateIconIndirect, DestroyIcon, HICON, ICONINFO, IsWindowVisible,
    KillTimer, MSGFLT_ALLOW, RegisterWindowMessageW, SM_CXSMICON, SetTimer, WM_COMMAND,
    WM_NCDESTROY, WM_SHOWWINDOW, WM_TIMER,
};
use windows::core::w;

const PREV: u32 = 1;
const TOGGLE: u32 = 2;
const NEXT: u32 = 3;
/// Timer ID used to install buttons right after the window first becomes visible.
const SHOWN_TIMER: usize = 0x626F;
/// Unique subclass identifier for `SetWindowSubclass` / `RemoveWindowSubclass`.
const SUBCLASS_ID: usize = 0x626F_7462;

pub struct ThumbBar {
    hwnd: HWND,
    taskbar: ITaskbarList3,
    play: HICON,
    pause: HICON,
    prev: HICON,
    next: HICON,
    playing: bool,
    visible: bool,
}

impl Drop for ThumbBar {
    fn drop(&mut self) {
        // SAFETY: All four `HICON` handles were created by `CreateIconIndirect` and owned solely by `ThumbBar`.
        unsafe {
            let _ = DestroyIcon(self.play);
            let _ = DestroyIcon(self.pause);
            let _ = DestroyIcon(self.prev);
            let _ = DestroyIcon(self.next);
        }
    }
}

/// Callback state owned by `ThumbBarHandle` and passed to the Win32 subclass proc.
struct Hook {
    on_event: Arc<dyn Fn(MediaControlEvent) + Send + Sync>,
    wake: Arc<dyn Fn() + Send + Sync>,
    created: u32,
    bar: Rc<RefCell<Option<ThumbBar>>>,
    detached: Rc<Cell<bool>>,
}

/// RAII handle for an installed Windows taskbar thumbnail toolbar.
/// Detaches the window subclass, frees the boxed hook, and destroys all `HICON` handles on drop.
/// Also self-detaches on `WM_NCDESTROY` if the `HWND` is destroyed before this handle drops.
pub struct ThumbBarHandle {
    hwnd: HWND,
    cell: Rc<RefCell<Option<ThumbBar>>>,
    detached: Rc<Cell<bool>>,
    hook_ptr: *mut Hook,
}

impl ThumbBarHandle {
    /// Installs the taskbar thumbnail buttons on `hwnd`.
    pub fn install(
        hwnd: *mut c_void,
        initial_playing: bool,
        on_event: Arc<dyn Fn(MediaControlEvent) + Send + Sync>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Self> {
        let hwnd = HWND(hwnd);
        // SAFETY: `hwnd` is a valid top-level Win32 window created on the current UI thread.
        unsafe {
            let taskbar: ITaskbarList3 =
                CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| tracing::warn!("taskbar buttons unavailable: {e}"))
                    .ok()?;
            taskbar.HrInit().ok()?;
            let px = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd)).max(16);
            let play = icon(px, Glyph::Play)?;
            let Some(pause) = icon(px, Glyph::Pause) else {
                let _ = DestroyIcon(play);
                return None;
            };
            let Some(prev) = icon(px, Glyph::Prev) else {
                let _ = DestroyIcon(play);
                let _ = DestroyIcon(pause);
                return None;
            };
            let Some(next) = icon(px, Glyph::Next) else {
                let _ = DestroyIcon(play);
                let _ = DestroyIcon(pause);
                let _ = DestroyIcon(prev);
                return None;
            };
            let bar = ThumbBar {
                hwnd,
                taskbar,
                play,
                pause,
                prev,
                next,
                playing: initial_playing,
                visible: true,
            };
            // Taskbar button exists only once the window shows; buttons added earlier never appear.
            if IsWindowVisible(hwnd).as_bool() {
                bar.add();
            }
            let cell = Rc::new(RefCell::new(Some(bar)));
            let detached = Rc::new(Cell::new(false));
            let created = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
            // Allow Explorer messages even when running elevated.
            for m in [created, WM_COMMAND] {
                let _ = ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, None);
            }
            let hook_ptr = Box::into_raw(Box::new(Hook {
                on_event,
                wake,
                created,
                bar: Rc::clone(&cell),
                detached: Rc::clone(&detached),
            }));
            if !SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, hook_ptr as usize).as_bool() {
                tracing::warn!("taskbar buttons: couldn't subclass the window");
                let _ = Box::from_raw(hook_ptr);
                return None;
            }
            Some(Self {
                hwnd,
                cell,
                detached,
                hook_ptr,
            })
        }
    }

    pub fn set_playing(&self, playing: bool) {
        if let Ok(mut guard) = self.cell.try_borrow_mut() {
            if let Some(bar) = guard.as_mut() {
                bar.set_playing(playing);
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if let Ok(mut guard) = self.cell.try_borrow_mut() {
            if let Some(bar) = guard.as_mut() {
                bar.set_visible(visible);
            }
        }
    }
}

impl Drop for ThumbBarHandle {
    fn drop(&mut self) {
        // SAFETY: If `WM_NCDESTROY` did not already detach the subclass, detach it here while
        // `self.hwnd` is still alive; reclaiming `Box::from_raw(hook_ptr)` and dropping `cell`
        // (destroying all `HICON`s) is then leak-free and race-free on the UI thread.
        if !self.detached.get() {
            unsafe {
                let _ = KillTimer(self.hwnd, SHOWN_TIMER);
                let _ = RemoveWindowSubclass(self.hwnd, Some(subclass), SUBCLASS_ID);
            }
            self.detached.set(true);
        }
        unsafe {
            let _ = Box::from_raw(self.hook_ptr);
        }
        if let Ok(mut guard) = self.cell.try_borrow_mut() {
            let _ = guard.take();
        }
    }
}

impl ThumbBar {
    fn buttons(&self) -> [THUMBBUTTON; 3] {
        let flags = if self.visible {
            THBF_ENABLED
        } else {
            THBF_HIDDEN
        };
        let (toggle, tip) = if self.playing {
            (self.pause, "Tạm dừng")
        } else {
            (self.play, "Phát")
        };
        [
            button(PREV, self.prev, "Bài trước", flags),
            button(TOGGLE, toggle, tip, flags),
            button(NEXT, self.next, "Bài tiếp theo", flags),
        ]
    }

    fn add(&self) {
        if !self.visible {
            return;
        }
        let buttons = self.buttons();
        // Adding twice fails; when buttons already exist, refresh them in-place.
        if unsafe { self.taskbar.ThumbBarAddButtons(self.hwnd, &buttons) }.is_err() {
            if let Err(e) = unsafe { self.taskbar.ThumbBarUpdateButtons(self.hwnd, &buttons) } {
                tracing::warn!("taskbar buttons: {e}");
            }
        }
    }

    fn set_playing(&mut self, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            if self.visible {
                let _ = unsafe { self.taskbar.ThumbBarUpdateButtons(self.hwnd, &self.buttons()) };
            }
        }
    }

    fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            if visible {
                self.add();
            } else {
                let _ = unsafe { self.taskbar.ThumbBarUpdateButtons(self.hwnd, &self.buttons()) };
            }
        }
    }
}

fn button(
    id: u32,
    icon: HICON,
    tip: &str,
    flags: windows::Win32::UI::Shell::THUMBBUTTONFLAGS,
) -> THUMBBUTTON {
    let mut sz = [0u16; 260];
    // Leave at least one trailing NUL terminator in the fixed UTF-16 buffer.
    for (d, s) in sz[..259].iter_mut().zip(tip.encode_utf16()) {
        *d = s;
    }
    THUMBBUTTON {
        dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
        iId: id,
        hIcon: icon,
        szTip: sz,
        dwFlags: flags,
        ..Default::default()
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let hook = unsafe { &*(data as *const Hook) };
    if msg == WM_NCDESTROY {
        let _ = unsafe { KillTimer(hwnd, SHOWN_TIMER) };
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID) };
        if let Ok(mut bar) = hook.bar.try_borrow_mut() {
            let _ = bar.take();
        }
        hook.detached.set(true);
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    if msg == WM_COMMAND && (wp.0 >> 16) as u32 == THBN_CLICKED {
        let ev = match (wp.0 & 0xffff) as u32 {
            PREV => Some(MediaControlEvent::Previous),
            TOGGLE => Some(MediaControlEvent::Toggle),
            NEXT => Some(MediaControlEvent::Next),
            _ => None,
        };
        if let Some(ev) = ev {
            (hook.on_event)(ev);
            (hook.wake)();
            return LRESULT(0);
        }
    }
    if msg == WM_SHOWWINDOW && wp.0 != 0 {
        // Give Explorer a moment to create the taskbar button first.
        unsafe { SetTimer(hwnd, SHOWN_TIMER, 250, None) };
    }
    let shown = msg == WM_TIMER && wp.0 == SHOWN_TIMER;
    if shown {
        let _ = unsafe { KillTimer(hwnd, SHOWN_TIMER) };
    }
    if shown || (hook.created != 0 && msg == hook.created) {
        // The window showed, or Explorer (re)created the taskbar button.
        if let Ok(bar) = hook.bar.try_borrow() {
            if let Some(bar) = bar.as_ref() {
                bar.add();
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[derive(Clone, Copy)]
enum Glyph {
    Play,
    Pause,
    Prev,
    Next,
}

/// Convex shapes in a unit square, white on transparent.
fn shapes(g: Glyph) -> Vec<Vec<(f32, f32)>> {
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    match g {
        Glyph::Play => vec![vec![(0.27, 0.16), (0.85, 0.5), (0.27, 0.84)]],
        Glyph::Pause => vec![rect(0.24, 0.18, 0.42, 0.82), rect(0.58, 0.18, 0.76, 0.82)],
        Glyph::Prev => vec![
            rect(0.18, 0.2, 0.3, 0.8),
            vec![(0.82, 0.2), (0.82, 0.8), (0.32, 0.5)],
        ],
        Glyph::Next => vec![
            rect(0.7, 0.2, 0.82, 0.8),
            vec![(0.18, 0.2), (0.68, 0.5), (0.18, 0.8)],
        ],
    }
}

fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    // Convex, either winding: the point is on the same side of every edge.
    let mut sign = 0.0f32;
    for i in 0..poly.len() {
        let (ax, ay) = poly[i];
        let (bx, by) = poly[(i + 1) % poly.len()];
        let c = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

/// Coverage of each pixel, 4×4 supersampled.
fn raster(px: i32, g: Glyph) -> Vec<u8> {
    let polys = shapes(g);
    let n = px as usize;
    let mut out = vec![0u8; n * n];
    for y in 0..n {
        for x in 0..n {
            let mut hit = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (x as f32 + (sx as f32 + 0.5) / 4.0) / n as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / 4.0) / n as f32;
                    if polys.iter().any(|p| inside(p, u, v)) {
                        hit += 1;
                    }
                }
            }
            out[y * n + x] = (hit * 255 / 16) as u8;
        }
    }
    out
}

fn icon(px: i32, g: Glyph) -> Option<HICON> {
    let alpha = raster(px, g);
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px,
                biHeight: -px,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color =
            CreateDIBSection(HDC::default(), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(color);
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, alpha.len());
        for (d, a) in dst.iter_mut().zip(&alpha) {
            *d = (*a as u32) << 24 | 0x00ff_ffff;
        }
        let row_bytes = (px as usize).div_ceil(16) * 2;
        let mask_bits = vec![0u8; row_bytes * px as usize];
        let mask = CreateBitmap(px, px, 1, 1, Some(mask_bits.as_ptr().cast()));
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .ok();
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_icons_rasterize_and_create_destroy_cleanly() {
        for glyph in [Glyph::Play, Glyph::Pause, Glyph::Prev, Glyph::Next] {
            let buf = raster(24, glyph);
            assert_eq!(buf.len(), 24 * 24);
            assert!(buf.contains(&255), "glyph should have opaque pixels");
            assert!(buf.contains(&0), "glyph should have transparent margin");
            let hicon = icon(24, glyph).expect("CreateIconIndirect should succeed");
            unsafe {
                let _ = DestroyIcon(hicon);
            }
        }
    }

    #[test]
    fn button_tooltip_encodes_utf16_nul_terminated() {
        let hicon = icon(16, Glyph::Pause).expect("icon");
        let b = button(TOGGLE, hicon, "Tạm dừng", THBF_ENABLED);
        let end = b.szTip.iter().position(|&c| c == 0).expect("NUL terminator");
        assert_eq!(String::from_utf16(&b.szTip[..end]).unwrap(), "Tạm dừng");
        unsafe {
            let _ = DestroyIcon(hicon);
        }
    }
}
