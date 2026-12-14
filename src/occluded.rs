//! Windows Z-order full-occlusion and virtual-desktop cloak detection.

use std::time::{Duration, Instant};

/// Occlusion polling cadence when unfocused and not minimized.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Conservative cap on rectangle fragmentation during subtraction so pathological Z-orders
/// never cause CPU spikes or false-positive occlusion.
const MAX_UNCOVERED_FRAGMENTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let r = Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        );
        (!r.is_empty()).then_some(r)
    }
}

/// Clips `target` against active monitor rectangles so off-screen overhangs or Win11
/// resize borders outside display bounds never create false uncovered slivers.
pub fn clip_rect_to_monitors(target: Rect, monitors: &[Rect]) -> Vec<Rect> {
    if target.is_empty() {
        return Vec::new();
    }
    if monitors.is_empty() {
        return vec![target];
    }
    monitors
        .iter()
        .filter_map(|&m| target.intersect(m))
        .collect()
}

/// Evaluates `DWMWA_CLOAKED` bitmask (`DWM_CLOAKED_APP | DWM_CLOAKED_SHELL | DWM_CLOAKED_INHERITED`).
pub const fn is_dwm_cloaked_flags(cloaked: u32) -> bool {
    cloaked != 0
}

/// Evaluates `GetLayeredWindowAttributes` opacity (`LWA_COLORKEY` = 0x1, `LWA_ALPHA` = 0x2).
pub const fn is_layered_attrs_opaque(ok: bool, flags: u32, alpha: u8) -> bool {
    const LWA_COLORKEY_BITS: u32 = 0x1;
    const LWA_ALPHA_BITS: u32 = 0x2;
    if !ok {
        return false;
    }
    if (flags & LWA_COLORKEY_BITS) != 0 {
        return false;
    }
    if (flags & LWA_ALPHA_BITS) != 0 && alpha < 255 {
        return false;
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowProps {
    pub visible: bool,
    pub minimized: bool,
    pub cloaked: bool,
    pub child: bool,
    pub ex_transparent: bool,
    pub ex_tool_window: bool,
    pub ex_layered: bool,
    pub layered_opaque: bool,
}

/// Returns true only for opaque, visible, non-minimized, non-cloaked top-level occluders.
pub fn should_count_as_occluder(p: WindowProps) -> bool {
    p.visible
        && !p.minimized
        && !p.cloaked
        && !p.child
        && !p.ex_transparent
        && !p.ex_tool_window
        && (!p.ex_layered || p.layered_opaque)
}

/// Subtracts `cover` from every rect in `uncovered`. Returns `false` if fragmentation exceeds
/// `MAX_UNCOVERED_FRAGMENTS` (caller should conservatively treat the window as visible).
fn subtract_rect(uncovered: &mut Vec<Rect>, cover: Rect) -> bool {
    if cover.is_empty() || uncovered.is_empty() {
        return true;
    }
    let mut next = Vec::with_capacity(uncovered.len());
    for &r in uncovered.iter() {
        if cover.right <= r.left
            || cover.left >= r.right
            || cover.bottom <= r.top
            || cover.top >= r.bottom
        {
            next.push(r);
            continue;
        }
        let ix0 = r.left.max(cover.left);
        let iy0 = r.top.max(cover.top);
        let ix1 = r.right.min(cover.right);
        let iy1 = r.bottom.min(cover.bottom);

        if iy0 > r.top {
            next.push(Rect::new(r.left, r.top, r.right, iy0));
        }
        if iy1 < r.bottom {
            next.push(Rect::new(r.left, iy1, r.right, r.bottom));
        }
        if ix0 > r.left {
            next.push(Rect::new(r.left, iy0, ix0, iy1));
        }
        if ix1 < r.right {
            next.push(Rect::new(ix1, iy0, r.right, iy1));
        }
        if next.len() > MAX_UNCOVERED_FRAGMENTS {
            return false;
        }
    }
    *uncovered = next;
    true
}

/// Exact 2D coverage test: returns `true` iff `coverers` cover 100% of `target` clipped to `monitors`.
#[cfg(test)]
pub fn is_fully_covered_on_monitors(target: Rect, monitors: &[Rect], coverers: &[Rect]) -> bool {
    if target.is_empty() {
        return false;
    }
    let mut uncovered = clip_rect_to_monitors(target, monitors);
    if uncovered.is_empty() {
        return !monitors.is_empty();
    }
    for &cover in coverers {
        if !subtract_rect(&mut uncovered, cover) {
            return false;
        }
        if uncovered.is_empty() {
            return true;
        }
    }
    uncovered.is_empty()
}

/// Exact 2D coverage test: returns `true` iff the union of `coverers` covers 100% of `target`.
#[cfg(test)]
pub fn is_fully_covered(target: Rect, coverers: &[Rect]) -> bool {
    is_fully_covered_on_monitors(target, &[], coverers)
}

/// Polls Windows Z-order occlusion at `POLL_INTERVAL` ONLY while unfocused and not minimized.
#[derive(Debug, Default)]
pub struct Watcher {
    occluded: bool,
    last_checked: Option<Instant>,
    active: bool,
}

impl Watcher {
    pub fn sync(
        &mut self,
        should_poll: bool,
        now: Instant,
        check: impl FnOnce() -> bool,
    ) -> bool {
        if !should_poll {
            self.active = false;
            self.last_checked = None;
            self.occluded = false;
            return false;
        }
        self.active = true;
        if self
            .last_checked
            .is_none_or(|t| now.saturating_duration_since(t) >= POLL_INTERVAL)
        {
            self.occluded = check();
            self.last_checked = Some(now);
        }
        self.occluded
    }

    pub fn is_occluded(&self) -> bool {
        self.occluded
    }

    pub fn clear_on_wake(&mut self) {
        self.occluded = false;
        self.last_checked = None;
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        if self.active {
            self.last_checked.map(|t| t + POLL_INTERVAL)
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn is_hwnd_occluded(hwnd_raw: isize) -> bool {
    use core::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE, GetLayeredWindowAttributes, GetWindow,
        GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible, WS_CHILD, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(
            hdc: *mut c_void,
            lprc_clip: *const RECT,
            lpfn_enum: unsafe extern "system" fn(
                hmonitor: *mut c_void,
                hdc_monitor: *mut c_void,
                lprc_monitor: *mut RECT,
                dw_data: LPARAM,
            ) -> BOOL,
            dw_data: LPARAM,
        ) -> BOOL;
    }

    unsafe extern "system" fn collect_monitor_rect(
        _hmonitor: *mut c_void,
        _hdc_monitor: *mut c_void,
        lprc_monitor: *mut RECT,
        dw_data: LPARAM,
    ) -> BOOL {
        if !lprc_monitor.is_null() && dw_data.0 != 0 {
            let rects = &mut *(dw_data.0 as *mut Vec<Rect>);
            let r = *lprc_monitor;
            let rect = Rect::new(r.left, r.top, r.right, r.bottom);
            if !rect.is_empty() {
                rects.push(rect);
            }
        }
        BOOL(1)
    }

    unsafe fn active_monitor_rects() -> Vec<Rect> {
        let mut rects = Vec::with_capacity(4);
        let ok = EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            collect_monitor_rect,
            LPARAM((&raw mut rects) as isize),
        );
        if ok.as_bool() {
            rects
        } else {
            Vec::new()
        }
    }

    unsafe fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && is_dwm_cloaked_flags(cloaked)
    }

    unsafe fn visible_rect(hwnd: HWND) -> Option<Rect> {
        let mut r = RECT::default();
        let ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast::<c_void>(),
            size_of::<RECT>() as u32,
        )
        .is_ok()
            || GetWindowRect(hwnd, &mut r).is_ok();
        if !ok {
            return None;
        }
        let rect = Rect::new(r.left, r.top, r.right, r.bottom);
        (!rect.is_empty()).then_some(rect)
    }

    unsafe fn is_layered_opaque(hwnd: HWND) -> bool {
        let mut alpha: u8 = 0;
        let mut flags = windows::Win32::UI::WindowsAndMessaging::LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        let ok =
            GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok();
        is_layered_attrs_opaque(ok, flags.0, alpha)
    }

    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: Win32 window/monitor inspection calls operate on OS handles and stack-allocated structs.
    unsafe {
        // Window on another Windows 10/11 Virtual Desktop is DWM-cloaked (`DWM_CLOAKED_SHELL`).
        if is_cloaked(hwnd) {
            return true;
        }
        let Some(target) = visible_rect(hwnd) else {
            return false;
        };
        let monitors = active_monitor_rects();
        let mut uncovered = clip_rect_to_monitors(target, &monitors);
        if uncovered.is_empty() {
            // Completely off-screen across all active monitors -> occluded.
            return !monitors.is_empty();
        }
        let mut cur = GetWindow(hwnd, GW_HWNDPREV).ok();
        let mut steps = 0usize;
        while let Some(w) = cur {
            if w.0.is_null() || steps >= 512 {
                break;
            }
            steps += 1;

            let visible = IsWindowVisible(w).as_bool();
            if visible {
                let minimized = IsIconic(w).as_bool();
                let style = GetWindowLongW(w, GWL_STYLE) as u32;
                let ex_style = GetWindowLongW(w, GWL_EXSTYLE) as u32;
                let child = (style & WS_CHILD.0) != 0;
                let ex_transparent = (ex_style & WS_EX_TRANSPARENT.0) != 0;
                let ex_tool_window = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
                let ex_layered = (ex_style & WS_EX_LAYERED.0) != 0;

                if !minimized && !child && !ex_transparent && !ex_tool_window {
                    let layered_opaque = !ex_layered || is_layered_opaque(w);
                    let props = WindowProps {
                        visible,
                        minimized,
                        cloaked: is_cloaked(w),
                        child,
                        ex_transparent,
                        ex_tool_window,
                        ex_layered,
                        layered_opaque,
                    };
                    if should_count_as_occluder(props) {
                        if let Some(cover) = visible_rect(w) {
                            if !subtract_rect(&mut uncovered, cover) {
                                return false;
                            }
                            if uncovered.is_empty() {
                                return true;
                            }
                        }
                    }
                }
            }

            cur = GetWindow(w, GW_HWNDPREV).ok();
        }
        false
    }
}

#[cfg(not(windows))]
pub fn is_hwnd_occluded(_hwnd_raw: isize) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occlusion_geometry_handles_single_multi_overlap_and_slivers() {
        let target = Rect::new(100, 100, 900, 700);

        // Single maximized / fullscreen window covers 100%.
        assert!(is_fully_covered(target, &[Rect::new(0, 0, 1920, 1080)]));
        assert!(is_fully_covered(target, &[target]));

        // Two side-by-side windows covering left + right halves.
        assert!(is_fully_covered(
            target,
            &[Rect::new(0, 0, 500, 800), Rect::new(500, 0, 1000, 800)]
        ));

        // Three overlapping windows together covering target.
        assert!(is_fully_covered(
            target,
            &[
                Rect::new(50, 50, 550, 450),
                Rect::new(500, 50, 950, 450),
                Rect::new(80, 400, 920, 750),
            ]
        ));

        // 1px visible sliver on any edge -> NOT occluded.
        assert!(!is_fully_covered(target, &[Rect::new(101, 100, 900, 700)]));
        assert!(!is_fully_covered(target, &[Rect::new(100, 101, 900, 700)]));
        assert!(!is_fully_covered(target, &[Rect::new(100, 100, 899, 700)]));
        assert!(!is_fully_covered(target, &[Rect::new(100, 100, 900, 699)]));

        // Four windows framing a 1x1 visible hole in the center -> NOT occluded.
        assert!(!is_fully_covered(
            target,
            &[
                Rect::new(100, 100, 900, 400),
                Rect::new(100, 401, 900, 700),
                Rect::new(100, 400, 500, 401),
                Rect::new(501, 400, 900, 401),
            ]
        ));

        // Empty coverers or degenerate target -> NOT occluded.
        assert!(!is_fully_covered(target, &[]));
        assert!(!is_fully_covered(Rect::new(10, 10, 10, 20), &[Rect::new(0, 0, 100, 100)]));
    }

    #[test]
    fn transparent_minimized_cloaked_and_tool_windows_are_ignored() {
        let opaque = WindowProps {
            visible: true,
            minimized: false,
            cloaked: false,
            child: false,
            ex_transparent: false,
            ex_tool_window: false,
            ex_layered: false,
            layered_opaque: true,
        };
        assert!(should_count_as_occluder(opaque));
        assert!(should_count_as_occluder(WindowProps { ex_layered: true, layered_opaque: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { visible: false, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { minimized: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { cloaked: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { child: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { ex_transparent: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { ex_tool_window: true, ..opaque }));
        assert!(!should_count_as_occluder(WindowProps { ex_layered: true, layered_opaque: false, ..opaque }));
    }

    #[test]
    fn watcher_polls_only_when_unfocused_and_not_minimized_at_1s_cadence() {
        let mut watcher = Watcher::default();
        let t0 = Instant::now();
        let mut checks = 0u32;

        // Focused or minimized -> zero polling and no deadline.
        assert!(!watcher.sync(false, t0, || { checks += 1; true }));
        assert_eq!(checks, 0);
        assert_eq!(watcher.next_deadline(), None);

        // Unfocused and visible -> polls once immediately, then holds result for 1s.
        assert!(watcher.sync(true, t0, || { checks += 1; true }));
        assert_eq!(checks, 1);
        assert_eq!(watcher.next_deadline(), Some(t0 + POLL_INTERVAL));

        assert!(watcher.sync(true, t0 + Duration::from_millis(500), || { checks += 1; false }));
        assert_eq!(checks, 1);

        // After 1s, re-polls and immediately observes visibility restored.
        assert!(!watcher.sync(true, t0 + POLL_INTERVAL, || { checks += 1; false }));
        assert_eq!(checks, 2);

        // Focus regained -> stops polling immediately.
        assert!(!watcher.sync(false, t0 + Duration::from_secs(2), || { checks += 1; true }));
        assert_eq!(checks, 2);
        assert_eq!(watcher.next_deadline(), None);
    }

    #[test]
    fn extended_frame_bounds_and_multimonitor_clipping_handle_win11_overhangs() {
        let mon_primary = Rect::new(0, 0, 1920, 1080);
        let mon_secondary = Rect::new(1920, 0, 3840, 1080);

        // Win11 maximized/snapped window with 7px overhang off the left/bottom of monitor 1:
        // once clipped to active monitor bounds, a maximized Edge window on mon_primary covers 100%.
        let target_with_overhang = Rect::new(-7, 0, 1280, 1087);
        assert!(is_fully_covered_on_monitors(
            target_with_overhang,
            &[mon_primary],
            &[Rect::new(0, 0, 1920, 1080)],
        ));

        // Window spanning across two monitors is NOT occluded if only monitor 1 is covered.
        let spanning = Rect::new(1600, 100, 2200, 700);
        assert!(!is_fully_covered_on_monitors(
            spanning,
            &[mon_primary, mon_secondary],
            &[mon_primary],
        ));
        // Covering both monitor halves -> occluded.
        assert!(is_fully_covered_on_monitors(
            spanning,
            &[mon_primary, mon_secondary],
            &[mon_primary, mon_secondary],
        ));

        // Completely off-screen window across active monitors -> occluded.
        assert!(is_fully_covered_on_monitors(
            Rect::new(-2000, 0, -1000, 600),
            &[mon_primary],
            &[],
        ));

        // DWM cloak & layered attribute helpers.
        assert!(is_dwm_cloaked_flags(0x2)); // DWM_CLOAKED_SHELL
        assert!(!is_dwm_cloaked_flags(0));
        assert!(is_layered_attrs_opaque(true, 0x2, 255));
        assert!(!is_layered_attrs_opaque(true, 0x2, 200));
        assert!(!is_layered_attrs_opaque(true, 0x1, 255));
        assert!(!is_layered_attrs_opaque(false, 0, 255));
    }
}
