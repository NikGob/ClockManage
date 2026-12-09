//! Windows: the mini timer's and the card's windows take the shape, styles, monitor bounds
//! and z-order Windows needs.
//!
//! The mini timer cuts its window to the pill with `SetWindowRgn` and disables DWM non-client
//! rendering/corners (`WindowKind::Shaped`). Waiting cards strip caption/border/snap styles
//! (`WS_POPUP`), extend the DWM frame across the client area (`DwmExtendFrameIntoClientArea`
//! with `-1` margins) so DWM composites per-pixel GL alpha cleanly over the desktop, and lock
//! to the target monitor in physical pixels. Passive cards run through `passive` using a
//! layered popup (`UpdateLayeredWindow`). Elsewhere this does nothing: the other platforms
//! use see-through native windows.

// The Win32 calls below.
#![allow(unsafe_code)]

use egui::Rect;

/// How the overlay window behaves on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayMode {
    Hidden,
    Passive,
    Waiting,
}

/// A notification thread has no COM apartment. WinRT toasts fail without one.
#[cfg(windows)]
pub fn init_com() {
    use windows_sys::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    let _ = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
}

#[cfg(not(windows))]
pub fn init_com() {}

#[cfg(windows)]
mod win {
    use std::collections::{HashMap, HashSet};
    use std::sync::{LazyLock, Mutex};

    use egui::Rect;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateRoundRectRgn, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, SetWindowRgn,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, EnumWindows, GWL_EXSTYLE, GWL_STYLE, GWLP_WNDPROC, GetClassNameW, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, MA_NOACTIVATE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE,
        SC_MOUSEMENU, SC_MOVE, SC_RESTORE, SC_SIZE, SM_CXSCREEN, SM_CYSCREEN, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowLongW, SetWindowPos, WINDOWPOS, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_STYLECHANGING, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING,
        WNDPROC, WS_BORDER, WS_CAPTION, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_STATICEDGE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    use super::OverlayMode;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum WindowKind {
        Overlay(OverlayMode),
        Shaped,
    }

    #[derive(Clone, Copy)]
    struct OverlayHook {
        prev_proc: isize,
        kind: WindowKind,
        locked_rect: Option<[i32; 4]>,
    }

    static HWNDS: LazyLock<Mutex<HashMap<String, isize>>> = LazyLock::new(Default::default);
    static DWM_INIT: LazyLock<Mutex<HashSet<isize>>> = LazyLock::new(Default::default);
    static DWM_EXTENDED: LazyLock<Mutex<HashSet<isize>>> = LazyLock::new(Default::default);
    static SHAPES: LazyLock<Mutex<HashMap<isize, Option<[i32; 5]>>>> = LazyLock::new(Default::default);
    static HOOKS: LazyLock<Mutex<HashMap<isize, OverlayHook>>> = LazyLock::new(Default::default);

    #[cfg(target_pointer_width = "64")]
    unsafe fn set_wndproc(hwnd: HWND, proc: isize) -> isize {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
        unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc) }
    }

    #[cfg(target_pointer_width = "32")]
    unsafe fn set_wndproc(hwnd: HWND, proc: isize) -> isize {
        unsafe { SetWindowLongW(hwnd, GWLP_WNDPROC, proc as i32) as isize }
    }

    /// Top-level window handle for `title`, cached across multiple windows of this process.
    fn hwnd_for(title: &str) -> Option<HWND> {
        let cached = {
            let g = HWNDS.lock().unwrap_or_else(|e| e.into_inner());
            g.get(title).copied()
        };
        let h = match cached.filter(|&h| unsafe { IsWindow(h as HWND) } != 0) {
            Some(h) => h,
            None => {
                let h = find(title)?;
                HWNDS.lock().unwrap_or_else(|e| e.into_inner()).insert(title.to_owned(), h);
                h
            }
        };
        Some(h as HWND)
    }

    fn init_dwm(h: isize, disable_nc: bool) {
        let first = DWM_INIT.lock().unwrap_or_else(|e| e.into_inner()).insert(h);
        if !first {
            return;
        }
        // No border, corner rounding, or open/close transitions from Windows 11.
        // `WindowKind::Shaped` (`cm-mini`) also disables NC rendering (`DWMNCRP_DISABLED`);
        // `cm-overlay` keeps the default NC policy so `DwmExtendFrameIntoClientArea(-1)`
        // composites its per-pixel alpha GL surface cleanly over the desktop.
        const DWMWA_NCRENDERING_POLICY: u32 = 2;
        const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWA_BORDER_COLOR: u32 = 34;
        let yes: u32 = 1;
        let no_frame: u32 = 1;
        let no_round: u32 = 1;
        let no_color: u32 = 0xFFFF_FFFE;
        unsafe {
            if disable_nc {
                DwmSetWindowAttribute(h as HWND, DWMWA_NCRENDERING_POLICY, (&raw const no_frame).cast(), 4);
            }
            DwmSetWindowAttribute(h as HWND, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const yes).cast(), 4);
            DwmSetWindowAttribute(h as HWND, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const no_round).cast(), 4);
            DwmSetWindowAttribute(h as HWND, DWMWA_BORDER_COLOR, (&raw const no_color).cast(), 4);
        }
    }

    /// Extend the DWM frame across the full client area (`-1` margins) for `cm-overlay` ONLY
    /// so DWM composites the WGL framebuffer's per-pixel premultiplied alpha over the desktop.
    fn extend_overlay_frame(hwnd: HWND, force: bool) {
        let h = hwnd as isize;
        let first = DWM_EXTENDED.lock().unwrap_or_else(|e| e.into_inner()).insert(h);
        if !first && !force {
            return;
        }
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &raw const margins);
        }
    }

    pub fn clip(ctx: &egui::Context, title: &str, shape: Option<(Rect, f32)>) {
        let Some(hwnd) = hwnd_for(title) else { return };
        let h = hwnd as isize;
        if shape.is_none() && SHAPES.lock().unwrap_or_else(|e| e.into_inner()).get(&h).copied().flatten().is_none() {
            return;
        }
        init_dwm(h, true);
        ensure_shaped_hook(hwnd);
        let ppp = ctx.pixels_per_point();
        let want = shape.map(|(r, radius)| {
            let px = |v: f32| (v * ppp).round() as i32;
            [px(r.left()), px(r.top()), px(r.right()), px(r.bottom()), px(radius * 2.0)]
        });
        {
            let mut shapes = SHAPES.lock().unwrap_or_else(|e| e.into_inner());
            match shapes.get(&h) {
                Some(&last) if last == want => return,
                None if want.is_none() => {
                    shapes.insert(h, None);
                    return;
                }
                _ => {
                    shapes.insert(h, want);
                }
            }
        }
        unsafe {
            match want {
                // The window owns the region from here on.
                Some([l, t, r, b, d]) => {
                    let rgn = CreateRoundRectRgn(l, t, r + 1, b + 1, d, d);
                    SetWindowRgn(hwnd, rgn, 1);
                }
                None => {
                    SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn raise(title: &str) {
        let Some(hwnd) = hwnd_for(title) else { return };
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    fn is_desktop_shell(hwnd: HWND) -> bool {
        let mut cls = [0u16; 32];
        let n = unsafe { GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) };
        if n <= 0 {
            return false;
        }
        let s = String::from_utf16_lossy(&cls[..n as usize]);
        s == "Progman" || s == "WorkerW"
    }

    pub fn target_monitor_px() -> Option<([i32; 4], f32)> {
        let fg = unsafe { GetForegroundWindow() };
        let fg_ok = !fg.is_null()
            && unsafe { IsWindowVisible(fg) } != 0
            && unsafe { IsIconic(fg) } == 0
            && !is_desktop_shell(fg)
            && {
                let mut r: RECT = unsafe { std::mem::zeroed() };
                let ok = unsafe { GetWindowRect(fg, &mut r) } != 0;
                ok && r.right > -8000 && r.bottom > -8000 && r.left < 32000 && r.right > r.left && r.bottom > r.top
            };
        let mut hmon: HMONITOR = if fg_ok {
            unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) }
        } else {
            std::ptr::null_mut()
        };
        if hmon.is_null() {
            let mut pt = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut pt) } != 0 {
                hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONULL) };
            }
        }
        if hmon.is_null() {
            hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        }
        if hmon.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } == 0 {
            return None;
        }
        let rc = mi.rcMonitor;
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let scale = if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0 && dpi_x > 0 {
            (dpi_x as f32 / 96.0).max(1.0)
        } else {
            1.0
        };
        Some(([rc.left, rc.top, w, h], scale))
    }

    #[allow(dead_code)]
    pub fn primary_screen() -> Option<Rect> {
        if let Some(([x, y, w, h], scale)) = target_monitor_px() {
            return Some(Rect::from_min_size(egui::pos2(x as f32 / scale, y as f32 / scale), egui::vec2(w as f32 / scale, h as f32 / scale)));
        }
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32)))
    }

    fn apply_overlay_styles(hwnd: HWND, mode: OverlayMode) -> bool {
        let cur_style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let want_style = (cur_style & !(WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX)) | WS_POPUP | WS_CLIPSIBLINGS;
        let cur_ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let mut want_ex = (cur_ex & !(WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_APPWINDOW | WS_EX_LAYERED)) | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        if mode != OverlayMode::Waiting {
            want_ex |= WS_EX_NOACTIVATE;
        } else {
            want_ex &= !WS_EX_NOACTIVATE;
        }
        let mut changed = false;
        if cur_style != want_style {
            unsafe { SetWindowLongW(hwnd, GWL_STYLE, want_style as i32) };
            changed = true;
        }
        if cur_ex != want_ex {
            unsafe { SetWindowLongW(hwnd, GWL_EXSTYLE, want_ex as i32) };
            changed = true;
        }
        changed
    }

    fn install_hook(hwnd: HWND, kind: WindowKind, rect_px: Option<[i32; 4]>) -> (bool, Option<WindowKind>, Option<[i32; 4]>) {
        let h = hwnd as isize;
        let mut hooks = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = hooks.get_mut(&h) {
            let prev = (Some(entry.kind), entry.locked_rect);
            entry.kind = kind;
            entry.locked_rect = rect_px;
            return (false, prev.0, prev.1);
        }
        drop(hooks);
        let self_proc = overlay_wndproc as *const () as isize;
        let prev_proc = unsafe { set_wndproc(hwnd, self_proc) };
        let mut hooks = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        if !hooks.contains_key(&h) && prev_proc != 0 && prev_proc != self_proc {
            hooks.insert(h, OverlayHook { prev_proc, kind, locked_rect: rect_px });
            return (true, None, None);
        }
        if let Some(entry) = hooks.get_mut(&h) {
            entry.kind = kind;
            entry.locked_rect = rect_px;
        }
        (false, None, None)
    }

    fn ensure_shaped_hook(hwnd: HWND) {
        let h = hwnd as isize;
        if HOOKS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&h) {
            return;
        }
        let (subclassed, _, _) = install_hook(hwnd, WindowKind::Shaped, None);
        if subclassed {
            unsafe {
                SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
        }
    }

    pub fn configure_overlay(title: &str, mode: OverlayMode, rect_px: Option<[i32; 4]>) {
        let Some(hwnd) = hwnd_for(title) else { return };
        init_dwm(hwnd as isize, false);
        let lock = if mode == OverlayMode::Hidden { None } else { rect_px };
        let (subclassed, prev_kind, prev_rect) = install_hook(hwnd, WindowKind::Overlay(mode), lock);
        let style_changed = apply_overlay_styles(hwnd, mode);
        if mode != OverlayMode::Hidden
            && let Some([x, y, w, h]) = lock
            && (subclassed || style_changed || prev_kind != Some(WindowKind::Overlay(mode)) || prev_rect != Some([x, y, w, h]))
        {
            unsafe {
                SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED);
            }
        } else if style_changed {
            unsafe {
                SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
        }
        let entering_waiting = mode == OverlayMode::Waiting && prev_kind != Some(WindowKind::Overlay(OverlayMode::Waiting));
        extend_overlay_frame(hwnd, subclassed || style_changed || entering_waiting);
    }

    pub fn place_and_raise(title: &str, mode: OverlayMode, rect_px: Option<[i32; 4]>, focus: bool) {
        let Some(hwnd) = hwnd_for(title) else { return };
        init_dwm(hwnd as isize, false);
        let (subclassed, prev_kind, _) = install_hook(hwnd, WindowKind::Overlay(mode), rect_px);
        let style_changed = apply_overlay_styles(hwnd, mode);
        unsafe {
            match rect_px {
                Some([x, y, w, h]) => {
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
                }
                None => {
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
                }
            }
            if focus {
                SetForegroundWindow(hwnd);
            }
        }
        let entering = prev_kind != Some(WindowKind::Overlay(mode));
        extend_overlay_frame(hwnd, subclassed || style_changed || entering || mode == OverlayMode::Waiting);
    }

    unsafe extern "system" fn overlay_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let h = hwnd as isize;
        let state = {
            let g = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
            g.get(&h).copied()
        };
        let Some(hook) = state else { return 0 };
        let prev = unsafe { std::mem::transmute::<isize, WNDPROC>(hook.prev_proc) };

        if msg == WM_NCDESTROY {
            HOOKS.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
            SHAPES.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
            DWM_INIT.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
            DWM_EXTENDED.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
            HWNDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, v| *v != h);
            return unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) };
        }

        if msg == WM_NCCALCSIZE && wparam != 0 {
            return 0;
        }

        if let WindowKind::Overlay(mode) = hook.kind {
            match msg {
                WM_STYLECHANGING if lparam != 0 => {
                    let ss = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
                    if wparam == GWL_STYLE as usize {
                        ss.styleNew = (ss.styleNew & !(WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX)) | WS_POPUP | WS_CLIPSIBLINGS;
                    } else if wparam == GWL_EXSTYLE as usize {
                        let mut ex = (ss.styleNew & !(WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE | WS_EX_APPWINDOW | WS_EX_LAYERED))
                            | WS_EX_TOOLWINDOW
                            | WS_EX_TOPMOST;
                        if mode != OverlayMode::Waiting {
                            ex |= WS_EX_NOACTIVATE;
                        } else {
                            ex &= !WS_EX_NOACTIVATE;
                        }
                        ss.styleNew = ex;
                    }
                }
                WM_NCHITTEST => {
                    if mode == OverlayMode::Passive {
                        return HTTRANSPARENT as LRESULT;
                    }
                    if mode == OverlayMode::Waiting {
                        return HTCLIENT as LRESULT;
                    }
                }
                WM_MOUSEACTIVATE if mode == OverlayMode::Passive => {
                    return MA_NOACTIVATE as LRESULT;
                }
                WM_SYSCOMMAND if mode != OverlayMode::Hidden => {
                    let cmd = (wparam as u32) & 0xFFF0;
                    if matches!(cmd, SC_MOVE | SC_SIZE | SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE | SC_MOUSEMENU | SC_KEYMENU) {
                        return 0;
                    }
                }
                WM_WINDOWPOSCHANGING if lparam != 0 => {
                    if let Some([x, y, w, h]) = hook.locked_rect {
                        let wp = unsafe { &mut *(lparam as *mut WINDOWPOS) };
                        if (wp.flags & SWP_NOMOVE) == 0 {
                            wp.x = x;
                            wp.y = y;
                        }
                        if (wp.flags & SWP_NOSIZE) == 0 {
                            wp.cx = w;
                            wp.cy = h;
                        }
                    }
                }
                _ => {}
            }
        }
        unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
    }

    /// The top-level window of this process with this title.
    fn find(title: &str) -> Option<isize> {
        struct Search {
            title: Vec<u16>,
            pid: u32,
            found: Option<isize>,
        }
        unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
            let s = unsafe { &mut *(data as *mut Search) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid != s.pid {
                return 1;
            }
            let mut buf = [0u16; 256];
            let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
            if n > 0 && buf[..n as usize] == s.title[..] {
                s.found = Some(hwnd as isize);
                return 0;
            }
            1
        }
        let mut s = Search { title: title.encode_utf16().collect(), pid: unsafe { GetCurrentProcessId() }, found: None };
        unsafe { EnumWindows(Some(each), (&raw mut s) as LPARAM) };
        s.found
    }

    #[cfg(test)]
    pub(super) fn has_hook_for(hwnd: HWND) -> bool {
        let h = hwnd as isize;
        HOOKS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&h)
            || SHAPES.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&h)
            || DWM_INIT.lock().unwrap_or_else(|e| e.into_inner()).contains(&h)
            || DWM_EXTENDED.lock().unwrap_or_else(|e| e.into_inner()).contains(&h)
    }

    #[cfg(test)]
    pub(super) fn is_dwm_extended(hwnd: HWND) -> bool {
        DWM_EXTENDED.lock().unwrap_or_else(|e| e.into_inner()).contains(&(hwnd as isize))
    }

    #[cfg(test)]
    pub(super) fn is_dwm_init(hwnd: HWND) -> bool {
        DWM_INIT.lock().unwrap_or_else(|e| e.into_inner()).contains(&(hwnd as isize))
    }
}

/// Cut the window titled `title` (one of ours) to `shape` — a rect in the window's points and
/// its corner radius — or give it its whole area back with `None`.
#[allow(dead_code)]
pub fn clip(ctx: &egui::Context, title: &str, shape: Option<(Rect, f32)>) {
    #[cfg(windows)]
    win::clip(ctx, title, shape);
    #[cfg(not(windows))]
    let _ = (ctx, title, shape);
}

/// Keep the window titled `title` above every other window without stealing focus.
#[allow(dead_code)]
pub fn raise(title: &str) {
    #[cfg(windows)]
    win::raise(title);
    #[cfg(not(windows))]
    let _ = title;
}

/// Physical monitor rect `[x, y, w, h]` and scale factor for the active/cursor monitor.
pub fn target_monitor_px() -> Option<([i32; 4], f32)> {
    #[cfg(windows)]
    {
        win::target_monitor_px()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The target monitor in points when the parent window cannot name one.
#[allow(dead_code)]
pub fn primary_screen() -> Option<Rect> {
    #[cfg(windows)]
    {
        win::primary_screen()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Subclasses the overlay window (once) and sets its styles, mode, and optional locked rect without showing it.
pub fn configure_overlay(title: &str, mode: OverlayMode, rect_px: Option<[i32; 4]>) {
    #[cfg(windows)]
    win::configure_overlay(title, mode, rect_px);
    #[cfg(not(windows))]
    let _ = (title, mode, rect_px);
}

/// Places the overlay on the target monitor, raises it to `HWND_TOPMOST`, and optionally focuses it.
pub fn place_and_raise(title: &str, mode: OverlayMode, rect_px: Option<[i32; 4]>, focus: bool) {
    #[cfg(windows)]
    win::place_and_raise(title, mode, rect_px, focus);
    #[cfg(not(windows))]
    let _ = (title, mode, rect_px, focus);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn target_monitor_is_sane() {
        let ([_x, _y, w, h], scale) = target_monitor_px().expect("target monitor");
        assert!(w > 0 && h > 0);
        assert!(scale >= 1.0);
    }

    #[test]
    fn overlay_subclass_enforces_styles_hittest_and_lock() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, HTCLIENT, HTTRANSPARENT, MA_NOACTIVATE, SC_MOVE, SWP_NOACTIVATE,
            SWP_NOZORDER, SendMessageW, SetWindowLongW, SetWindowPos, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_SYSCOMMAND, WS_BORDER, WS_CAPTION, WS_EX_APPWINDOW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        };

        let title = "cm-winshape-test-overlay-unique";
        let wide_cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let wide_title: Vec<u16> = format!("{title}\0").encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW,
                wide_cls.as_ptr(),
                wide_title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                400,
                300,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());

        let locked = [60, 70, 640, 480];
        configure_overlay(title, OverlayMode::Passive, Some(locked));
        assert!(win::is_dwm_init(hwnd));
        assert!(win::is_dwm_extended(hwnd));
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(style & (WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_SYSMENU), 0);
        assert_ne!(style & WS_POPUP, 0);
        assert_eq!(ex & (WS_EX_APPWINDOW | WS_EX_LAYERED), 0);
        assert_ne!(ex & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST), 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, 0) }, HTTRANSPARENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_MOUSEACTIVATE, 0, 0) }, MA_NOACTIVATE as isize);

        // Even if winit re-applies WS_CAPTION / WS_EX_LAYERED, WM_STYLECHANGING strips them.
        unsafe {
            SetWindowLongW(hwnd, GWL_STYLE, (WS_CAPTION | WS_BORDER | WS_SYSMENU) as i32);
            SetWindowLongW(hwnd, GWL_EXSTYLE, (WS_EX_APPWINDOW | WS_EX_LAYERED) as i32);
        }
        let style2 = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex2 = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(style2 & (WS_CAPTION | WS_BORDER | WS_SYSMENU), 0);
        assert_eq!(ex2 & (WS_EX_APPWINDOW | WS_EX_LAYERED), 0);

        // Switch to Waiting: no WS_EX_NOACTIVATE, HTCLIENT hit-test, 0px border, locked bounds, SC_MOVE blocked.
        configure_overlay(title, OverlayMode::Waiting, Some(locked));
        assert!(win::is_dwm_extended(hwnd));
        let ex3 = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(ex3 & WS_EX_NOACTIVATE, 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, 0) }, HTCLIENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCCALCSIZE, 1, 0) }, 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_SYSCOMMAND, SC_MOVE as usize, 0) }, 0);

        // Attempt to move/resize to another rect -> clamped by WM_WINDOWPOSCHANGING.
        unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), 10, 10, 200, 150, SWP_NOACTIVATE | SWP_NOZORDER) };
        let mut wr: RECT = unsafe { std::mem::zeroed() };
        let mut cr: RECT = unsafe { std::mem::zeroed() };
        assert_ne!(unsafe { GetWindowRect(hwnd, &mut wr) }, 0);
        assert_ne!(unsafe { GetClientRect(hwnd, &mut cr) }, 0);
        assert_eq!([wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top], locked);
        assert_eq!([cr.right - cr.left, cr.bottom - cr.top], [locked[2], locked[3]]);

        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        assert!(!win::has_hook_for(hwnd));
    }

    #[test]
    fn shaped_clip_never_extends_dwm_frame_and_none_noop() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW};

        let title = "cm-winshape-test-shaped-unique";
        let wide_cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let wide_title: Vec<u16> = format!("{title}\0").encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                wide_cls.as_ptr(),
                wide_title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                320,
                120,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());

        let ctx = egui::Context::default();
        clip(&ctx, title, None);
        assert!(!win::has_hook_for(hwnd));

        clip(&ctx, title, Some((Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 100.0)), 28.0)));
        assert!(win::is_dwm_init(hwnd));
        assert!(!win::is_dwm_extended(hwnd));

        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        assert!(!win::has_hook_for(hwnd));
    }
}
