use std::sync::atomic::{AtomicUsize, Ordering};

use egui::{CursorIcon, Order, PointerButton, Pos2, Rect, Sense, Vec2, pos2};
use winit::window::ResizeDirection;

use crate::ui::state::WindowActions;

const RESIZE_EDGE_PX: f32 = 4.0;
const RESIZE_CORNER_PX: f32 = 8.0;

/// Active Win32 native `WM_NCHITTEST` subclass count. While `> 0`, Windows handles all 8 resize
/// edges/corners natively at OS compositor speed, so egui skips its 8 foreground fallback areas.
static NATIVE_FRAMELESS_SUBCLASS_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoHideEdge {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcHitTest {
    Outside,
    Client,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Unpacks signed 16-bit screen coordinates from Win32 `WM_NCHITTEST` `lParam`.
/// Preserves negative coordinates on monitors positioned left of or above the primary monitor.
#[inline]
pub fn unpack_lparam_coords(lparam: isize) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

/// Scales the logical resize edge/corner widths (`4px` / `8px` at 96 DPI) to physical pixels.
#[inline]
pub fn scaled_resize_metrics(dpi: u32) -> (i32, i32) {
    let scale = dpi.max(96) as f32 / 96.0;
    let edge = (RESIZE_EDGE_PX * scale).round().max(RESIZE_EDGE_PX) as i32;
    let corner = (RESIZE_CORNER_PX * scale).round().max(RESIZE_CORNER_PX) as i32;
    (edge, corner)
}

/// Computes the maximized client rectangle inside `WM_NCCALCSIZE` so `WS_THICKFRAME` border
/// overhang never clips off-screen, while keeping a 1px strip for an auto-hide taskbar.
pub fn compute_maximized_client_rect(
    proposed: WinRect,
    work: Option<WinRect>,
    monitor: Option<WinRect>,
    frame_x: i32,
    frame_y: i32,
    autohide_edge: Option<AutoHideEdge>,
) -> WinRect {
    let mut rc = match work {
        Some(w) if w.right > w.left && w.bottom > w.top => WinRect {
            left: proposed.left.max(w.left),
            top: proposed.top.max(w.top),
            right: proposed.right.min(w.right),
            bottom: proposed.bottom.min(w.bottom),
        },
        _ => WinRect {
            left: proposed.left + frame_x.max(0),
            top: proposed.top + frame_y.max(0),
            right: proposed.right - frame_x.max(0),
            bottom: proposed.bottom - frame_y.max(0),
        },
    };

    if let (Some(w), Some(m), Some(edge)) = (work, monitor, autohide_edge) {
        if w == m {
            match edge {
                AutoHideEdge::Left if rc.right - rc.left > 1 => rc.left += 1,
                AutoHideEdge::Top if rc.bottom - rc.top > 1 => rc.top += 1,
                AutoHideEdge::Right if rc.right - rc.left > 1 => rc.right -= 1,
                AutoHideEdge::Bottom if rc.bottom - rc.top > 1 => rc.bottom -= 1,
                _ => {}
            }
        }
    }

    if rc.right <= rc.left || rc.bottom <= rc.top {
        proposed
    } else {
        rc
    }
}

/// Classifies a screen-space cursor position for `WM_NCHITTEST`.
/// Interior always returns `NcHitTest::Client` so top-bar controls and egui titlebar drag
/// (`window.drag_window()` -> native Aero Snap) work with zero interference.
pub fn hit_test_nc_border(
    window_rect: WinRect,
    cursor: (i32, i32),
    edge_px: i32,
    corner_px: i32,
    allow_resize: bool,
) -> NcHitTest {
    let (x, y) = cursor;
    if x < window_rect.left
        || x >= window_rect.right
        || y < window_rect.top
        || y >= window_rect.bottom
    {
        return NcHitTest::Outside;
    }

    let width = window_rect.right - window_rect.left;
    let height = window_rect.bottom - window_rect.top;
    let edge = edge_px.max(1);
    let corner = corner_px.max(edge);
    if !allow_resize || width < corner * 2 + 4 || height < corner * 2 + 4 {
        return NcHitTest::Client;
    }

    let left_corner = x < window_rect.left + corner;
    let right_corner = x >= window_rect.right - corner;
    let top_corner = y < window_rect.top + corner;
    let bottom_corner = y >= window_rect.bottom - corner;

    match (left_corner, right_corner, top_corner, bottom_corner) {
        (true, _, true, _) => return NcHitTest::TopLeft,
        (_, true, true, _) => return NcHitTest::TopRight,
        (true, _, _, true) => return NcHitTest::BottomLeft,
        (_, true, _, true) => return NcHitTest::BottomRight,
        _ => {}
    }

    if x < window_rect.left + edge {
        NcHitTest::Left
    } else if x >= window_rect.right - edge {
        NcHitTest::Right
    } else if y < window_rect.top + edge {
        NcHitTest::Top
    } else if y >= window_rect.bottom - edge {
        NcHitTest::Bottom
    } else {
        NcHitTest::Client
    }
}

#[cfg(windows)]
mod win32_subclass {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::rc::Rc;
    use std::sync::atomic::Ordering;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::Shell::{
        ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETSTATE, ABM_GETTASKBARPOS, ABS_AUTOHIDE,
        APPBARDATA, DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT,
        HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, NCCALCSIZE_PARAMS, SM_CXFRAME,
        SM_CXPADDEDBORDER, SM_CYFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongW, SetWindowPos, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    use super::{
        AutoHideEdge, NATIVE_FRAMELESS_SUBCLASS_COUNT, NcHitTest, WinRect,
        compute_maximized_client_rect, hit_test_nc_border, scaled_resize_metrics,
        unpack_lparam_coords,
    };

    /// Distinct from `ThumbBarHandle` (`0x626F_7462`) and `TrayHandle` (`0x626F_7472`).
    const FRAMELESS_SUBCLASS_ID: usize = 0x626F_7766;

    struct Hook {
        mini_player: Rc<Cell<bool>>,
        fullscreen: Rc<Cell<bool>>,
        detached: Rc<Cell<bool>>,
    }

    pub struct FramelessWindowHandle {
        hwnd: HWND,
        mini_player: Rc<Cell<bool>>,
        fullscreen: Rc<Cell<bool>>,
        detached: Rc<Cell<bool>>,
        hook_ptr: *mut Hook,
    }

    #[inline]
    fn to_win_rect(r: RECT) -> WinRect {
        WinRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }

    #[inline]
    unsafe fn has_thickframe(hwnd: HWND) -> bool {
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        (style & WS_THICKFRAME.0) != 0
    }

    unsafe fn detect_autohide_edge(monitor: WinRect) -> Option<AutoHideEdge> {
        let mut abd = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) };
        if (state & ABS_AUTOHIDE as usize) == 0 {
            return None;
        }
        if unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) } == 0 {
            return None;
        }
        // Only apply the 1px strip when the auto-hide taskbar actually lives on this monitor.
        let tb = abd.rc;
        let overlaps = tb.right > monitor.left
            && tb.left < monitor.right
            && tb.bottom > monitor.top
            && tb.top < monitor.bottom;
        if !overlaps {
            return None;
        }
        match abd.uEdge {
            ABE_LEFT => Some(AutoHideEdge::Left),
            ABE_TOP => Some(AutoHideEdge::Top),
            ABE_RIGHT => Some(AutoHideEdge::Right),
            ABE_BOTTOM => Some(AutoHideEdge::Bottom),
            _ => None,
        }
    }

    unsafe extern "system" fn frameless_subclass(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _id: usize,
        data: usize,
    ) -> LRESULT {
        let hook = unsafe { &*(data as *const Hook) };

        if msg == WM_NCDESTROY {
            let _ =
                unsafe { RemoveWindowSubclass(hwnd, Some(frameless_subclass), FRAMELESS_SUBCLASS_ID) };
            hook.detached.set(true);
            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
        }

        if msg == WM_NCCALCSIZE {
            if wp.0 == 0 || lp.0 == 0 {
                return LRESULT(0);
            }
            let is_zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
            let thickframe = unsafe { has_thickframe(hwnd) };
            if is_zoomed && thickframe && !hook.fullscreen.get() && !hook.mini_player.get() {
                // SAFETY: When `wParam != 0`, `lParam` points to a mutable `NCCALCSIZE_PARAMS`.
                let params = unsafe { &mut *(lp.0 as *mut NCCALCSIZE_PARAMS) };
                let proposed_raw = params.rgrc[0];
                let proposed = to_win_rect(proposed_raw);

                let (work, monitor) = unsafe {
                    let hmon = MonitorFromRect(&proposed_raw, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if !hmon.is_invalid() && GetMonitorInfoW(hmon, &mut info).as_bool() {
                        (Some(to_win_rect(info.rcWork)), Some(to_win_rect(info.rcMonitor)))
                    } else {
                        (None, None)
                    }
                };
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                let pad = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
                let frame_x = unsafe { GetSystemMetricsForDpi(SM_CXFRAME, dpi) } + pad;
                let frame_y = unsafe { GetSystemMetricsForDpi(SM_CYFRAME, dpi) } + pad;
                let autohide_edge = match (work, monitor) {
                    (Some(w), Some(m)) if w == m => unsafe { detect_autohide_edge(m) },
                    _ => None,
                };
                let adjusted = compute_maximized_client_rect(
                    proposed,
                    work,
                    monitor,
                    frame_x,
                    frame_y,
                    autohide_edge,
                );
                params.rgrc[0] = RECT {
                    left: adjusted.left,
                    top: adjusted.top,
                    right: adjusted.right,
                    bottom: adjusted.bottom,
                };
            }
            return LRESULT(0);
        }

        if msg == WM_NCHITTEST {
            let mut raw_rc = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut raw_rc) }.is_err() {
                return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            }
            let allow_resize = !hook.mini_player.get()
                && !hook.fullscreen.get()
                && !unsafe { IsZoomed(hwnd) }.as_bool()
                && unsafe { has_thickframe(hwnd) };
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let (edge_px, corner_px) = scaled_resize_metrics(dpi);
            let cursor = unpack_lparam_coords(lp.0);
            let hit = hit_test_nc_border(
                to_win_rect(raw_rc),
                cursor,
                edge_px,
                corner_px,
                allow_resize,
            );
            return match hit {
                NcHitTest::Outside => unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
                NcHitTest::Client => LRESULT(HTCLIENT as isize),
                NcHitTest::Left => LRESULT(HTLEFT as isize),
                NcHitTest::Right => LRESULT(HTRIGHT as isize),
                NcHitTest::Top => LRESULT(HTTOP as isize),
                NcHitTest::Bottom => LRESULT(HTBOTTOM as isize),
                NcHitTest::TopLeft => LRESULT(HTTOPLEFT as isize),
                NcHitTest::TopRight => LRESULT(HTTOPRIGHT as isize),
                NcHitTest::BottomLeft => LRESULT(HTBOTTOMLEFT as isize),
                NcHitTest::BottomRight => LRESULT(HTBOTTOMRIGHT as isize),
            };
        }

        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }

    impl FramelessWindowHandle {
        pub fn install(hwnd: *mut c_void) -> Option<Self> {
            let hwnd = HWND(hwnd);
            // SAFETY: `hwnd` is a live top-level Win32 window created on the current UI thread.
            unsafe {
                // Ensure Aero Snap, maximize bounds, and DWM frame styles are present before
                // installing `WM_NCCALCSIZE` / `WM_NCHITTEST` handling.
                let cur_style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let required = WS_CAPTION.0
                    | WS_THICKFRAME.0
                    | WS_MINIMIZEBOX.0
                    | WS_MAXIMIZEBOX.0
                    | WS_SYSMENU.0;
                if (cur_style & required) != required {
                    let _ = SetWindowLongW(hwnd, GWL_STYLE, (cur_style | required) as i32);
                }

                let mini_player = Rc::new(Cell::new(false));
                let fullscreen = Rc::new(Cell::new(false));
                let detached = Rc::new(Cell::new(false));
                let hook_ptr = Box::into_raw(Box::new(Hook {
                    mini_player: Rc::clone(&mini_player),
                    fullscreen: Rc::clone(&fullscreen),
                    detached: Rc::clone(&detached),
                }));

                if !SetWindowSubclass(
                    hwnd,
                    Some(frameless_subclass),
                    FRAMELESS_SUBCLASS_ID,
                    hook_ptr as usize,
                )
                .as_bool()
                {
                    tracing::warn!("SetWindowSubclass for frameless window failed");
                    let _ = Box::from_raw(hook_ptr);
                    return None;
                }

                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                NATIVE_FRAMELESS_SUBCLASS_COUNT.fetch_add(1, Ordering::Release);

                Some(Self {
                    hwnd,
                    mini_player,
                    fullscreen,
                    detached,
                    hook_ptr,
                })
            }
        }

        pub fn set_state(&self, mini_player: bool, fullscreen: bool) {
            self.mini_player.set(mini_player);
            self.fullscreen.set(fullscreen);
        }
    }

    impl Drop for FramelessWindowHandle {
        fn drop(&mut self) {
            if !self.detached.get() {
                // SAFETY: Detaches subclass while `self.hwnd` is still alive, before freeing `hook_ptr`.
                unsafe {
                    let _ = RemoveWindowSubclass(
                        self.hwnd,
                        Some(frameless_subclass),
                        FRAMELESS_SUBCLASS_ID,
                    );
                }
                self.detached.set(true);
            }
            NATIVE_FRAMELESS_SUBCLASS_COUNT.fetch_sub(1, Ordering::AcqRel);
            // SAFETY: `hook_ptr` was allocated via `Box::into_raw` and subclass is now detached.
            unsafe {
                let _ = Box::from_raw(self.hook_ptr);
            }
        }
    }
}

#[cfg(windows)]
pub use win32_subclass::FramelessWindowHandle;

pub fn hit_test_resize_direction(screen: Rect, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    if !screen.contains(pos) {
        return None;
    }

    let left_corner = pos.x <= screen.left() + RESIZE_CORNER_PX;
    let right_corner = pos.x >= screen.right() - RESIZE_CORNER_PX;
    let top_corner = pos.y <= screen.top() + RESIZE_CORNER_PX;
    let bottom_corner = pos.y >= screen.bottom() - RESIZE_CORNER_PX;

    match (left_corner, right_corner, top_corner, bottom_corner) {
        (true, _, true, _) => return Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => return Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => return Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => return Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        _ => {}
    }

    if pos.x <= screen.left() + RESIZE_EDGE_PX {
        Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
    } else if pos.x >= screen.right() - RESIZE_EDGE_PX {
        Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
    } else if pos.y <= screen.top() + RESIZE_EDGE_PX {
        Some((ResizeDirection::North, CursorIcon::ResizeVertical))
    } else if pos.y >= screen.bottom() - RESIZE_EDGE_PX {
        Some((ResizeDirection::South, CursorIcon::ResizeVertical))
    } else {
        None
    }
}

fn resize_zones(screen: Rect) -> [(&'static str, Rect, ResizeDirection, CursorIcon); 8] {
    [
        (
            "bong_resize_nw",
            Rect::from_min_max(
                screen.left_top(),
                pos2(
                    screen.left() + RESIZE_CORNER_PX,
                    screen.top() + RESIZE_CORNER_PX,
                ),
            ),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            "bong_resize_ne",
            Rect::from_min_max(
                pos2(screen.right() - RESIZE_CORNER_PX, screen.top()),
                pos2(screen.right(), screen.top() + RESIZE_CORNER_PX),
            ),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            "bong_resize_sw",
            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - RESIZE_CORNER_PX),
                pos2(screen.left() + RESIZE_CORNER_PX, screen.bottom()),
            ),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            "bong_resize_se",
            Rect::from_min_max(
                pos2(
                    screen.right() - RESIZE_CORNER_PX,
                    screen.bottom() - RESIZE_CORNER_PX,
                ),
                screen.right_bottom(),
            ),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            "bong_resize_w",
            Rect::from_min_max(
                pos2(screen.left(), screen.top() + RESIZE_CORNER_PX),
                pos2(
                    screen.left() + RESIZE_EDGE_PX,
                    screen.bottom() - RESIZE_CORNER_PX,
                ),
            ),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "bong_resize_e",
            Rect::from_min_max(
                pos2(
                    screen.right() - RESIZE_EDGE_PX,
                    screen.top() + RESIZE_CORNER_PX,
                ),
                pos2(screen.right(), screen.bottom() - RESIZE_CORNER_PX),
            ),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "bong_resize_n",
            Rect::from_min_max(
                pos2(screen.left() + RESIZE_CORNER_PX, screen.top()),
                pos2(
                    screen.right() - RESIZE_CORNER_PX,
                    screen.top() + RESIZE_EDGE_PX,
                ),
            ),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            "bong_resize_s",
            Rect::from_min_max(
                pos2(
                    screen.left() + RESIZE_CORNER_PX,
                    screen.bottom() - RESIZE_EDGE_PX,
                ),
                pos2(screen.right() - RESIZE_CORNER_PX, screen.bottom()),
            ),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
    ]
}

pub fn handle_edge_resize_hit_targets(
    ctx: &egui::Context,
    window_maximized: bool,
    actions: &mut WindowActions,
) {
    if window_maximized || NATIVE_FRAMELESS_SUBCLASS_COUNT.load(Ordering::Acquire) > 0 {
        return;
    }
    let screen = ctx.screen_rect();
    if screen.width() < RESIZE_CORNER_PX * 2.0 + 4.0
        || screen.height() < RESIZE_CORNER_PX * 2.0 + 4.0
    {
        return;
    }

    for (id_name, rect, dir, cursor) in resize_zones(screen) {
        egui::Area::new(egui::Id::new(id_name))
            .order(Order::Foreground)
            .interactable(true)
            .movable(false)
            .constrain(false)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (_, resp) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(cursor);
                    if ctx.input(|i| i.pointer.primary_pressed()) {
                        actions.start_resize = Some(dir);
                    }
                }
            });
    }

    if actions.start_resize.is_none() {
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if let Some((dir, cursor)) = hit_test_resize_direction(screen, pos) {
                ctx.set_cursor_icon(cursor);
                if ctx.input(|i| i.pointer.primary_pressed()) {
                    actions.start_resize = Some(dir);
                }
            }
        }
    }
}

pub fn handle_drag_response(resp: &egui::Response, actions: &mut WindowActions) {
    if resp.double_clicked() {
        actions.toggle_maximize = true;
    } else if resp.drag_started_by(PointerButton::Primary) {
        actions.start_drag = true;
    }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn hit_test_resize_prioritizes_all_four_corners_over_edges() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));

        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 2.0)),
            Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 2.0)),
            Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 698.0)),
            Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 698.0)),
            Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
        );

        assert_eq!(
            hit_test_resize_direction(screen, pos2(500.0, 2.0)),
            Some((ResizeDirection::North, CursorIcon::ResizeVertical))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(500.0, 698.0)),
            Some((ResizeDirection::South, CursorIcon::ResizeVertical))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(2.0, 350.0)),
            Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
        );
        assert_eq!(
            hit_test_resize_direction(screen, pos2(998.0, 350.0)),
            Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
        );
        assert_eq!(hit_test_resize_direction(screen, pos2(995.0, 350.0)), None);
        assert_eq!(hit_test_resize_direction(screen, pos2(500.0, 350.0)), None);
    }

    #[test]
    fn nccalcsize_maximized_clamps_thickframe_overhang_and_handles_autohide_taskbar() {
        let monitor = WinRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = WinRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        // Standard Windows maximize overhangs by 8px on each side at 96 DPI.
        let proposed = WinRect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1040,
        };
        assert_eq!(
            compute_maximized_client_rect(proposed, Some(work), Some(monitor), 8, 8, None),
            work
        );

        // Already-clamped rect must not be double-inset.
        assert_eq!(
            compute_maximized_client_rect(work, Some(work), Some(monitor), 8, 8, None),
            work
        );

        // Mixed-DPI secondary monitor with negative coordinates (left of primary).
        let sec_mon = WinRect {
            left: -2560,
            top: 0,
            right: 0,
            bottom: 1440,
        };
        let sec_work = WinRect {
            left: -2560,
            top: 0,
            right: 0,
            bottom: 1380,
        };
        let sec_proposed = WinRect {
            left: -2572,
            top: -12,
            right: 12,
            bottom: 1392,
        };
        assert_eq!(
            compute_maximized_client_rect(
                sec_proposed,
                Some(sec_work),
                Some(sec_mon),
                12,
                12,
                None
            ),
            sec_work
        );

        // Auto-hide taskbar (`work == monitor`) reserves 1px on the taskbar edge.
        let full_proposed = WinRect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert_eq!(
            compute_maximized_client_rect(
                full_proposed,
                Some(monitor),
                Some(monitor),
                8,
                8,
                Some(AutoHideEdge::Bottom)
            ),
            WinRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1079
            }
        );
        assert_eq!(
            compute_maximized_client_rect(
                full_proposed,
                Some(monitor),
                Some(monitor),
                8,
                8,
                Some(AutoHideEdge::Top)
            ),
            WinRect {
                left: 0,
                top: 1,
                right: 1920,
                bottom: 1080
            }
        );

        // Fallback frame inset when monitor info is unavailable.
        assert_eq!(
            compute_maximized_client_rect(proposed, None, None, 8, 8, None),
            work
        );
    }

    #[test]
    fn nchittest_handles_all_borders_negative_monitors_dpi_and_preserves_client_controls() {
        // Window located on a monitor left of primary (negative X).
        let rect = WinRect {
            left: -1200,
            top: -100,
            right: -40,
            bottom: 640,
        };
        let (edge_100, corner_100) = scaled_resize_metrics(96);
        assert_eq!((edge_100, corner_100), (4, 8));
        assert_eq!(scaled_resize_metrics(144), (6, 12));
        assert_eq!(scaled_resize_metrics(192), (8, 16));

        // Signed 16-bit lParam unpacking preserves negative multi-monitor coordinates.
        let neg_lp = (((-100i16 as u16 as usize) << 16) | (-1200i16 as u16 as usize)) as isize;
        assert_eq!(unpack_lparam_coords(neg_lp), (-1200, -100));

        // Corners win over edges.
        assert_eq!(
            hit_test_nc_border(rect, (-1199, -99), edge_100, corner_100, true),
            NcHitTest::TopLeft
        );
        assert_eq!(
            hit_test_nc_border(rect, (-41, -99), edge_100, corner_100, true),
            NcHitTest::TopRight
        );
        assert_eq!(
            hit_test_nc_border(rect, (-1199, 639), edge_100, corner_100, true),
            NcHitTest::BottomLeft
        );
        assert_eq!(
            hit_test_nc_border(rect, (-41, 639), edge_100, corner_100, true),
            NcHitTest::BottomRight
        );

        // Edges outside corner span.
        assert_eq!(
            hit_test_nc_border(rect, (-600, -98), edge_100, corner_100, true),
            NcHitTest::Top
        );
        assert_eq!(
            hit_test_nc_border(rect, (-600, 638), edge_100, corner_100, true),
            NcHitTest::Bottom
        );
        assert_eq!(
            hit_test_nc_border(rect, (-1198, 250), edge_100, corner_100, true),
            NcHitTest::Left
        );
        assert_eq!(
            hit_test_nc_border(rect, (-42, 250), edge_100, corner_100, true),
            NcHitTest::Right
        );

        // Interior (including top-bar buttons and titlebar drag zone) stays Client.
        assert_eq!(
            hit_test_nc_border(rect, (-600, -80), edge_100, corner_100, true),
            NcHitTest::Client
        );
        assert_eq!(
            hit_test_nc_border(rect, (-64, -80), edge_100, corner_100, true),
            NcHitTest::Client
        );

        // Maximized / fullscreen / mini-player (`allow_resize = false`) never hijacks edges.
        assert_eq!(
            hit_test_nc_border(rect, (-1199, -99), edge_100, corner_100, false),
            NcHitTest::Client
        );
        assert_eq!(
            hit_test_nc_border(rect, (-41, 639), edge_100, corner_100, false),
            NcHitTest::Client
        );

        // Outside window rect returns Outside.
        assert_eq!(
            hit_test_nc_border(rect, (-1201, 200), edge_100, corner_100, true),
            NcHitTest::Outside
        );
    }
}
