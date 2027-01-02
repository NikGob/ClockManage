//! Native full-monitor waiting alarm and confirmation cards on Windows via Direct3D 11 +
//! DirectComposition (`crate::dcomp`).
//!
//! Why not `eframe::glow` + `DwmExtendFrameIntoClientArea`: WGL on NVIDIA Windows 11 drops
//! transparent alpha behind translucent scrims (turning `0.9 * surface` black/tinted), and
//! secondary winit viewports lag reveal and taskbar coverage. Keeping a pre-warmed
//! `WS_EX_NOREDIRECTIONBITMAP` popup on its own `cm-waiting` thread gives instant full-monitor
//! reveal (including over the taskbar), true 90% Material scrim translucency, full keyboard/mouse
//! /IME-free UTF-16 input, monitor-native VSync animation, and 0% CPU sleep when resting.
//!
//! Elsewhere (`not(windows)`) this module is a no-op; `overlay.rs` draws transparent waiting
//! viewports directly.

use std::sync::Arc;

use clockmanage_backend::Shared;
use nikgob_md3e::Theme;
use serde_json::Value;

use crate::host::Bridge;

/// Pre-warms the waiting card thread, hidden `HWND`, DirectComposition device/target and fonts.
pub fn init(bridge: Arc<Bridge>, shared: Arc<Shared>) {
    #[cfg(windows)]
    win::init(bridge, shared);
    #[cfg(not(windows))]
    let _ = (bridge, shared);
}

/// Syncs the active UI theme (`ColorScheme` + `reduced_motion`) to the waiting renderer.
pub fn sync_theme(theme: Theme) {
    #[cfg(windows)]
    win::sync_theme(theme);
    #[cfg(not(windows))]
    let _ = theme;
}

/// Wakes the waiting window so it refreshes snapshot state (e.g. `waiting_ms` and stale auto-close).
pub fn sync_state() {
    #[cfg(windows)]
    win::sync_state();
}

/// Shows or updates a waiting card (`await`, `wake`, `segment`, `prep`, `ask`, `day`, note).
pub fn show(card: Value, serial: u64, bridge: Arc<Bridge>) {
    #[cfg(windows)]
    win::show(card, serial, bridge);
    #[cfg(not(windows))]
    let _ = (card, serial, bridge);
}

/// Dismisses any active waiting card cleanly.
pub fn hide() {
    #[cfg(windows)]
    win::hide();
}

#[cfg(any(windows, test))]
mod input {
    use egui::{Key, Pos2, Rect, Vec2, pos2, vec2};

    /// Computes full-monitor physical bounds `[x, y, w, h]` and logical viewport size in dp.
    pub(crate) fn monitor_screen_layout(monitor: ([i32; 4], f32)) -> ([i32; 4], Vec2, f32) {
        let ([x, y, w, h], scale) = monitor;
        let w = w.max(1);
        let h = h.max(1);
        let ppp = scale.max(1.0);
        ([x, y, w, h], vec2(w as f32 / ppp, h as f32 / ppp), ppp)
    }

    /// Builds the logical `screen_rect` matching `(0, 0)..(w / ppp, h / ppp)`.
    pub(crate) fn screen_rect_dp(w_px: i32, h_px: i32, ppp: f32) -> Rect {
        let ppp = ppp.max(1.0);
        Rect::from_min_size(Pos2::ZERO, vec2(w_px.max(1) as f32 / ppp, h_px.max(1) as f32 / ppp))
    }

    /// Converts signed 16-bit Win32 `lParam` client coordinates to logical egui points.
    pub(crate) fn client_pos_dp(lparam: isize, ppp: f32) -> Pos2 {
        let x = ((lparam as usize & 0xFFFF) as u16 as i16) as f32;
        let y = (((lparam as usize >> 16) & 0xFFFF) as u16 as i16) as f32;
        let ppp = ppp.max(1.0);
        pos2(x / ppp, y / ppp)
    }

    /// Translates Win32 Virtual-Key codes (`WM_KEYDOWN` / `WM_KEYUP` `wParam`) to `egui::Key`.
    pub(crate) fn vk_to_egui_key(vk: u16) -> Option<Key> {
        Some(match vk {
            0x08 => Key::Backspace,
            0x09 => Key::Tab,
            0x0D => Key::Enter,
            0x1B => Key::Escape,
            0x20 => Key::Space,
            0x21 => Key::PageUp,
            0x22 => Key::PageDown,
            0x23 => Key::End,
            0x24 => Key::Home,
            0x25 => Key::ArrowLeft,
            0x26 => Key::ArrowUp,
            0x27 => Key::ArrowRight,
            0x28 => Key::ArrowDown,
            0x2D => Key::Insert,
            0x2E => Key::Delete,
            0x30 | 0x60 => Key::Num0,
            0x31 | 0x61 => Key::Num1,
            0x32 | 0x62 => Key::Num2,
            0x33 | 0x63 => Key::Num3,
            0x34 | 0x64 => Key::Num4,
            0x35 | 0x65 => Key::Num5,
            0x36 | 0x66 => Key::Num6,
            0x37 | 0x67 => Key::Num7,
            0x38 | 0x68 => Key::Num8,
            0x39 | 0x69 => Key::Num9,
            0x41 => Key::A,
            0x42 => Key::B,
            0x43 => Key::C,
            0x44 => Key::D,
            0x45 => Key::E,
            0x46 => Key::F,
            0x47 => Key::G,
            0x48 => Key::H,
            0x49 => Key::I,
            0x4A => Key::J,
            0x4B => Key::K,
            0x4C => Key::L,
            0x4D => Key::M,
            0x4E => Key::N,
            0x4F => Key::O,
            0x50 => Key::P,
            0x51 => Key::Q,
            0x52 => Key::R,
            0x53 => Key::S,
            0x54 => Key::T,
            0x55 => Key::U,
            0x56 => Key::V,
            0x57 => Key::W,
            0x58 => Key::X,
            0x59 => Key::Y,
            0x5A => Key::Z,
            0x6B | 0xBB => Key::Plus,
            0x6D | 0xBD => Key::Minus,
            0x6E | 0xBE => Key::Period,
            0x6F | 0xBF => Key::Slash,
            0x70 => Key::F1,
            0x71 => Key::F2,
            0x72 => Key::F3,
            0x73 => Key::F4,
            0x74 => Key::F5,
            0x75 => Key::F6,
            0x76 => Key::F7,
            0x77 => Key::F8,
            0x78 => Key::F9,
            0x79 => Key::F10,
            0x7A => Key::F11,
            0x7B => Key::F12,
            0xBA => Key::Semicolon,
            0xBC => Key::Comma,
            0xC0 => Key::Backtick,
            0xDB => Key::OpenBracket,
            0xDC => Key::Backslash,
            0xDD => Key::CloseBracket,
            0xDE => Key::Quote,
            _ => return None,
        })
    }

    /// Decodes a `WM_CHAR` UTF-16 code unit, pairing surrogate halves and filtering control/Ctrl-chord chars.
    pub(crate) fn decode_wm_char(pending_surrogate: &mut Option<u16>, code_unit: u16, ctrl_chord: bool) -> Option<char> {
        if (0xD800..=0xDBFF).contains(&code_unit) {
            *pending_surrogate = Some(code_unit);
            return None;
        }
        let ch = if (0xDC00..=0xDFFF).contains(&code_unit) {
            let hi = pending_surrogate.take()?;
            char::decode_utf16([hi, code_unit]).next()?.ok()?
        } else {
            *pending_surrogate = None;
            char::from_u32(u32::from(code_unit))?
        };
        if ctrl_chord || ch.is_control() || (ch as u32) < 0x20 {
            return None;
        }
        Some(ch)
    }

    /// Encodes `text` as null-terminated UTF-16 with Windows `\r\n` line endings for `CF_UNICODETEXT`.
    pub(crate) fn encode_clipboard_utf16(text: &str) -> Vec<u16> {
        let mut normalized = String::with_capacity(text.len());
        let mut prev_cr = false;
        for ch in text.chars() {
            if ch == '\n' && !prev_cr {
                normalized.push('\r');
            }
            normalized.push(ch);
            prev_cr = ch == '\r';
        }
        normalized.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Decodes null-terminated UTF-16 clipboard contents into `\n`-normalized UTF-8.
    pub(crate) fn decode_clipboard_utf16(units: &[u16]) -> Option<String> {
        let len = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        if len == 0 {
            return None;
        }
        let s = String::from_utf16_lossy(&units[..len]).replace("\r\n", "\n");
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(windows)]
mod win {
    #![allow(unsafe_code)]

    use std::collections::VecDeque;
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Once, OnceLock};
    use std::time::{Duration, Instant};

    use clockmanage_backend::Shared;
    use egui::{CursorIcon, Event, Key, Modifiers, OutputCommand, PointerButton, ViewportId};
    use nikgob_md3e::{ColorScheme, Theme};
    use serde_json::Value;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HMODULE, HWND, LPARAM, LRESULT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, ValidateRect,
    };
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Threading::{INFINITE, SetEvent, WaitForSingleObject};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT,
        VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, HTCLIENT,
        HWND_TOPMOST, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT, LoadCursorW, MSG,
        MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassExW, SC_CLOSE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE, SC_MOUSEMENU,
        SC_MOVE, SC_RESTORE, SC_SIZE, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetCursor, SetForegroundWindow,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WINDOWPOS, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND,
        WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDBLCLK, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SYSCOMMAND, WM_SYSKEYDOWN,
        WM_SYSKEYUP, WM_WINDOWPOSCHANGING, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::PCWSTR;
    use windows_sys::Win32::Foundation::CloseHandle as sys_close_handle;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::Threading::CreateEventW as sys_create_event;
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext};

    use super::input::{client_pos_dp, decode_clipboard_utf16, decode_wm_char, encode_clipboard_utf16, monitor_screen_layout, screen_rect_dp, vk_to_egui_key};
    use crate::dcomp::{DCompDevice, DCompTarget, EguiPainter};
    use crate::host::{Bridge, Card};
    use crate::overlay::{self, State};

    const CF_UNICODETEXT_FMT: u32 = 13;
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

    enum Cmd {
        Show { card: Value, serial: u64 },
        Hide,
        SyncState,
    }

    struct SharedInput {
        cmds: VecDeque<Cmd>,
        theme: Option<Theme>,
        bridge: Option<Arc<Bridge>>,
        shared: Option<Arc<Shared>>,
    }

    struct Mailbox {
        input: Mutex<SharedInput>,
        /// Auto-reset Win32 event HANDLE stored as `isize` so `Mailbox` stays `Send + Sync`.
        wake_event: isize,
    }

    impl Drop for Mailbox {
        fn drop(&mut self) {
            if self.wake_event != 0 {
                unsafe {
                    sys_close_handle(self.wake_event as windows_sys::Win32::Foundation::HANDLE);
                }
            }
        }
    }

    impl Mailbox {
        fn wake(&self) {
            if self.wake_event != 0 {
                unsafe {
                    let _ = SetEvent(HANDLE(self.wake_event as *mut core::ffi::c_void));
                }
            }
        }
    }

    static MAILBOX: OnceLock<Arc<Mailbox>> = OnceLock::new();
    static WAITING_ACTIVE: AtomicBool = AtomicBool::new(false);
    static CLASS_ONCE: Once = Once::new();

    fn ensure_started(bridge: Option<Arc<Bridge>>, shared: Option<Arc<Shared>>) -> Arc<Mailbox> {
        let mb = MAILBOX.get_or_init(|| {
            let evt = unsafe { sys_create_event(std::ptr::null(), 0, 0, std::ptr::null()) };
            let mb = Arc::new(Mailbox {
                input: Mutex::new(SharedInput {
                    cmds: VecDeque::new(),
                    theme: None,
                    bridge: bridge.clone(),
                    shared: shared.clone(),
                }),
                wake_event: evt as isize,
            });
            let thread_mb = mb.clone();
            std::thread::Builder::new()
                .name("cm-waiting".into())
                .spawn(move || run_thread(thread_mb))
                .expect("spawn waiting overlay thread");
            mb
        });
        let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
        if g.bridge.is_none()
            && let Some(b) = bridge
        {
            g.bridge = Some(b);
        }
        if g.shared.is_none()
            && let Some(s) = shared
        {
            g.shared = Some(s);
        }
        mb.clone()
    }

    pub fn init(bridge: Arc<Bridge>, shared: Arc<Shared>) {
        bridge.set_shared(shared.clone());
        let _ = ensure_started(Some(bridge), Some(shared));
    }

    pub fn sync_theme(theme: Theme) {
        let Some(mb) = MAILBOX.get() else { return };
        let changed = {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if g.theme == Some(theme) {
                false
            } else {
                g.theme = Some(theme);
                true
            }
        };
        if changed {
            mb.wake();
        }
    }

    pub fn sync_state() {
        if !WAITING_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        let Some(mb) = MAILBOX.get() else { return };
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(g.cmds.back(), Some(Cmd::SyncState)) {
                g.cmds.push_back(Cmd::SyncState);
            }
        }
        mb.wake();
    }

    pub fn show(card: Value, serial: u64, bridge: Arc<Bridge>) {
        let shared = bridge.shared();
        let mb = ensure_started(Some(bridge.clone()), shared);
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            WAITING_ACTIVE.store(true, Ordering::Relaxed);
            bridge.waiting_visible.store(true, Ordering::Relaxed);
            g.cmds.push_back(Cmd::Show { card, serial });
        }
        mb.wake();
    }

    pub fn hide() {
        let Some(mb) = MAILBOX.get() else { return };
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            g.cmds.push_back(Cmd::Hide);
        }
        mb.wake();
    }

    pub(super) struct WindowInput {
        events: Vec<Event>,
        ppp: f32,
        has_focus: bool,
        cursor: CursorIcon,
        tracking_leave: bool,
        buttons_down: u8,
        pending_surrogate: Option<u16>,
        pub(super) locked_rect: Option<[i32; 4]>,
        display_dirty: bool,
        pointer_inside: bool,
    }

    impl WindowInput {
        fn new() -> Self {
            Self {
                events: Vec::new(),
                ppp: 1.0,
                has_focus: false,
                cursor: CursorIcon::Default,
                tracking_leave: false,
                buttons_down: 0,
                pending_surrogate: None,
                locked_rect: None,
                display_dirty: false,
                pointer_inside: false,
            }
        }

        fn has_pending_work(&self) -> bool {
            !self.events.is_empty() || self.display_dirty
        }

        fn reset_interaction(&mut self) {
            self.events.clear();
            self.has_focus = false;
            self.cursor = CursorIcon::Default;
            self.tracking_leave = false;
            if self.buttons_down != 0 {
                self.buttons_down = 0;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            self.pending_surrogate = None;
            self.locked_rect = None;
            self.display_dirty = false;
            self.pointer_inside = false;
        }
    }

    fn key_down(vk: VIRTUAL_KEY) -> bool {
        unsafe { GetKeyState(i32::from(vk.0)) < 0 }
    }

    fn current_modifiers() -> Modifiers {
        let ctrl = key_down(VK_CONTROL);
        Modifiers {
            alt: key_down(VK_MENU),
            ctrl,
            shift: key_down(VK_SHIFT),
            mac_cmd: false,
            command: ctrl,
        }
    }

    fn is_modifier_vk(vk: u16) -> bool {
        matches!(
            VIRTUAL_KEY(vk),
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU
        )
    }

    fn cursor_resource(icon: CursorIcon) -> Option<PCWSTR> {
        Some(match icon {
            CursorIcon::None => return None,
            CursorIcon::PointingHand => IDC_HAND,
            CursorIcon::Text | CursorIcon::VerticalText => IDC_IBEAM,
            CursorIcon::Crosshair => IDC_CROSS,
            CursorIcon::NotAllowed | CursorIcon::NoDrop => IDC_NO,
            CursorIcon::Wait | CursorIcon::Progress => IDC_WAIT,
            CursorIcon::Move | CursorIcon::AllScroll | CursorIcon::Grab | CursorIcon::Grabbing => IDC_SIZEALL,
            CursorIcon::ResizeVertical => IDC_SIZENS,
            CursorIcon::ResizeHorizontal => IDC_SIZEWE,
            CursorIcon::ResizeNwSe => IDC_SIZENWSE,
            CursorIcon::ResizeNeSw => IDC_SIZENESW,
            _ => IDC_ARROW,
        })
    }

    fn apply_cursor_icon(icon: CursorIcon) {
        let hcur = cursor_resource(icon).and_then(|res| unsafe { LoadCursorW(None, res) }.ok());
        unsafe {
            SetCursor(hcur);
        }
    }

    fn track_mouse_leave(hwnd: HWND) {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    fn read_clipboard_text(hwnd: HWND) -> Option<String> {
        unsafe { OpenClipboard(Some(hwnd)) }.ok()?;
        let out = (|| {
            let handle = unsafe { GetClipboardData(CF_UNICODETEXT_FMT) }.ok()?;
            let hmem = HGLOBAL(handle.0);
            let bytes = unsafe { GlobalSize(hmem) };
            let len = bytes / 2;
            if len == 0 {
                return None;
            }
            let ptr = unsafe { GlobalLock(hmem) } as *const u16;
            if ptr.is_null() {
                return None;
            }
            let units = unsafe { std::slice::from_raw_parts(ptr, len) };
            let decoded = decode_clipboard_utf16(units);
            unsafe {
                let _ = GlobalUnlock(hmem);
            }
            decoded
        })();
        unsafe {
            let _ = CloseClipboard();
        }
        out
    }

    fn write_clipboard_text(hwnd: HWND, text: &str) {
        let utf16 = encode_clipboard_utf16(text);
        let bytes = utf16.len().saturating_mul(size_of::<u16>());
        let Ok(hmem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }) else { return };
        let ptr = unsafe { GlobalLock(hmem) } as *mut u16;
        if ptr.is_null() {
            unsafe {
                let _ = GlobalFree(Some(hmem));
            }
            return;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
            let _ = GlobalUnlock(hmem);
        }
        if unsafe { OpenClipboard(Some(hwnd)) }.is_err() {
            unsafe {
                let _ = GlobalFree(Some(hmem));
            }
            return;
        }
        let ok = unsafe { EmptyClipboard().is_ok() && SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0))).is_ok() };
        unsafe {
            let _ = CloseClipboard();
        }
        if !ok {
            unsafe {
                let _ = GlobalFree(Some(hmem));
            }
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_NCCALCSIZE && wparam.0 != 0 {
            return LRESULT(0);
        }
        if msg == WM_CLOSE {
            return LRESULT(0);
        }
        if msg == WM_ERASEBKGND {
            return LRESULT(1);
        }
        if msg == WM_PAINT {
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            return LRESULT(0);
        }
        if msg == WM_NCHITTEST {
            return LRESULT(HTCLIENT as isize);
        }
        if msg == WM_SYSCOMMAND {
            let cmd = (wparam.0 as u32) & 0xFFF0;
            if matches!(cmd, SC_MOVE | SC_SIZE | SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE | SC_MOUSEMENU | SC_KEYMENU | SC_CLOSE) {
                return LRESULT(0);
            }
        }

        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowInput;
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let st = unsafe { &mut *ptr };

        match msg {
            WM_WINDOWPOSCHANGING if lparam.0 != 0 => {
                if let Some([x, y, w, h]) = st.locked_rect {
                    let wp = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
                    if (wp.flags.0 & SWP_NOMOVE.0) == 0 {
                        wp.x = x;
                        wp.y = y;
                    }
                    if (wp.flags.0 & SWP_NOSIZE.0) == 0 {
                        wp.cx = w;
                        wp.cy = h;
                    }
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if (lparam.0 as u32 & 0xFFFF) == HTCLIENT {
                    apply_cursor_icon(st.cursor);
                    return LRESULT(1);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETFOCUS => {
                st.has_focus = true;
                st.events.push(Event::WindowFocused(true));
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                st.has_focus = false;
                st.pending_surrogate = None;
                st.buttons_down = 0;
                st.events.push(Event::WindowFocused(false));
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                st.buttons_down = 0;
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                st.display_dirty = true;
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let pos = client_pos_dp(lparam.0, st.ppp);
                st.pointer_inside = true;
                if !st.tracking_leave {
                    track_mouse_leave(hwnd);
                    st.tracking_leave = true;
                }
                st.events.push(Event::PointerMoved(pos));
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                st.tracking_leave = false;
                st.pointer_inside = false;
                st.events.push(Event::PointerGone);
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK | WM_XBUTTONDOWN => {
                let (button, bit, ret) = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => (PointerButton::Primary, 1u8, 0isize),
                    WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => (PointerButton::Secondary, 2u8, 0isize),
                    WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => (PointerButton::Middle, 4u8, 0isize),
                    _ => {
                        let xb = ((wparam.0 >> 16) & 0xFFFF) as u16;
                        if xb == 1 {
                            (PointerButton::Extra1, 8u8, 1isize)
                        } else {
                            (PointerButton::Extra2, 16u8, 1isize)
                        }
                    }
                };
                if st.buttons_down == 0 {
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
                st.buttons_down |= bit;
                let pos = client_pos_dp(lparam.0, st.ppp);
                st.pointer_inside = true;
                st.events.push(Event::PointerMoved(pos));
                st.events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers: current_modifiers(),
                });
                LRESULT(ret)
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
                let (button, bit, ret) = match msg {
                    WM_LBUTTONUP => (PointerButton::Primary, 1u8, 0isize),
                    WM_RBUTTONUP => (PointerButton::Secondary, 2u8, 0isize),
                    WM_MBUTTONUP => (PointerButton::Middle, 4u8, 0isize),
                    _ => {
                        let xb = ((wparam.0 >> 16) & 0xFFFF) as u16;
                        if xb == 1 {
                            (PointerButton::Extra1, 8u8, 1isize)
                        } else {
                            (PointerButton::Extra2, 16u8, 1isize)
                        }
                    }
                };
                st.buttons_down &= !bit;
                if st.buttons_down == 0 {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                let pos = client_pos_dp(lparam.0, st.ppp);
                st.events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    modifiers: current_modifiers(),
                });
                LRESULT(ret)
            }
            WM_MOUSEWHEEL => {
                let delta_y = ((wparam.0 >> 16) as u16 as i16) as f32 / 120.0;
                st.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, delta_y),
                    phase: egui::TouchPhase::Move,
                    modifiers: current_modifiers(),
                });
                LRESULT(0)
            }
            WM_MOUSEHWHEEL => {
                let delta_x = -(((wparam.0 >> 16) as u16 as i16) as f32 / 120.0);
                st.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(delta_x, 0.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: current_modifiers(),
                });
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                let vk = (wparam.0 & 0xFFFF) as u16;
                let mods = current_modifiers();
                if is_modifier_vk(vk) {
                    st.events.push(Event::ModifiersChanged(mods));
                } else if let Some(key) = vk_to_egui_key(vk) {
                    let shortcut = pressed && mods.ctrl && !mods.alt && !mods.shift;
                    if shortcut && key == Key::C {
                        st.events.push(Event::Copy);
                    } else if shortcut && key == Key::X {
                        st.events.push(Event::Cut);
                    } else if shortcut && key == Key::V {
                        if let Some(txt) = read_clipboard_text(hwnd) {
                            st.events.push(Event::Paste(txt));
                        }
                    } else if shortcut && key == Key::Insert {
                        st.events.push(Event::Copy);
                    } else if pressed && !mods.ctrl && !mods.alt && mods.shift && key == Key::Insert {
                        if let Some(txt) = read_clipboard_text(hwnd) {
                            st.events.push(Event::Paste(txt));
                        }
                    } else if pressed && !mods.ctrl && !mods.alt && mods.shift && key == Key::Delete {
                        st.events.push(Event::Cut);
                    } else {
                        st.events.push(Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers: mods,
                        });
                    }
                }
                if matches!(msg, WM_KEYDOWN | WM_KEYUP) {
                    LRESULT(0)
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_CHAR => {
                let code_unit = (wparam.0 & 0xFFFF) as u16;
                let mods = current_modifiers();
                if let Some(ch) = decode_wm_char(&mut st.pending_surrogate, code_unit, mods.ctrl && !mods.alt) {
                    st.events.push(Event::Text(ch.to_string()));
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn create_waiting_hwnd(input: &mut WindowInput) -> windows::core::Result<HWND> {
        let cls_name: Vec<u16> = "cm-waiting-overlay\0".encode_utf16().collect();
        let hinst: HMODULE = unsafe { GetModuleHandleW(None)? };
        CLASS_ONCE.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_name.as_ptr()),
                ..Default::default()
            };
            unsafe {
                RegisterClassExW(&wc);
            }
        });
        let title: Vec<u16> = "ClockManage Waiting\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                PCWSTR(cls_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (input as *mut WindowInput) as isize);
        }
        const DWMWA_NCRENDERING_POLICY: u32 = 2;
        const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWA_BORDER_COLOR: u32 = 34;
        let yes: u32 = 1;
        let no_frame: u32 = 1;
        let no_round: u32 = 1;
        let no_color: u32 = 0xFFFF_FFFE;
        let raw_hwnd = hwnd.0 as windows_sys::Win32::Foundation::HWND;
        unsafe {
            DwmSetWindowAttribute(raw_hwnd, DWMWA_NCRENDERING_POLICY, (&raw const no_frame).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const yes).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const no_round).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_BORDER_COLOR, (&raw const no_color).cast(), 4);
        }
        Ok(hwnd)
    }

    fn new_waiting_context(theme: Theme) -> egui::Context {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::prepare_fonts(&mut defs);
        ctx.set_fonts(defs);
        nikgob_md3e::icons::install(&ctx);
        apply_theme_to_context(&ctx, theme);
        ctx
    }

    fn apply_theme_to_context(ctx: &egui::Context, theme: Theme) {
        theme.install(ctx);
        ctx.all_styles_mut(|style| crate::text_rendering().apply_to_visuals(&mut style.visuals));
    }

    fn monitor_of_hwnd(hwnd: HWND) -> Option<([i32; 4], f32)> {
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if hmon.0.is_null() {
            return None;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
            let rc = mi.rcMonitor;
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if w > 0 && h > 0 {
                let mut dpi_x = 0u32;
                let mut dpi_y = 0u32;
                let sys_hmon = hmon.0 as windows_sys::Win32::Graphics::Gdi::HMONITOR;
                let scale = if unsafe { GetDpiForMonitor(sys_hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0 && dpi_x > 0 {
                    (dpi_x as f32 / 96.0).max(1.0)
                } else {
                    1.0
                };
                return Some(([rc.left, rc.top, w, h], scale));
            }
        }
        None
    }

    fn fallback_monitor_px(hwnd: HWND) -> ([i32; 4], f32) {
        if let Some(m) = monitor_of_hwnd(hwnd) {
            return m;
        }
        let hmon = unsafe { MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY) };
        if !hmon.0.is_null() {
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
                let rc = mi.rcMonitor;
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w > 0 && h > 0 {
                    return ([rc.left, rc.top, w, h], 1.0);
                }
            }
        }
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        ([0, 0, w.max(1280), h.max(720)], 1.0)
    }

    fn drain_messages() {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn has_pending_cmd(mb: &Mailbox) -> bool {
        let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
        if !g.cmds.is_empty() {
            return true;
        }
        drop(g);
        let evt = HANDLE(mb.wake_event as *mut core::ffi::c_void);
        !evt.is_invalid() && unsafe { WaitForSingleObject(evt, 0) } == WAIT_OBJECT_0
    }

    fn wait_for_wake(mb: &Mailbox, win_input: &mut WindowInput, wake_on_input: bool, deadline: Option<Instant>) {
        loop {
            drain_messages();
            if !wake_on_input {
                win_input.reset_interaction();
            }
            {
                let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if !g.cmds.is_empty() {
                    return;
                }
            }
            if wake_on_input && win_input.has_pending_work() {
                return;
            }
            let timeout_ms = match deadline {
                None => INFINITE,
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return;
                    }
                    let ms = dl.saturating_duration_since(now).as_millis().min(u128::from(u32::MAX - 1));
                    (ms as u32).max(1)
                }
            };
            let evt = [HANDLE(mb.wake_event as *mut core::ffi::c_void)];
            let res = unsafe { MsgWaitForMultipleObjectsEx(Some(&evt), timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if res == WAIT_OBJECT_0 {
                return;
            }
            if res == WAIT_FAILED {
                std::thread::sleep(Duration::from_millis(16));
                return;
            }
        }
    }

    pub(super) struct WaitingWindow {
        hwnd: HWND,
        input: Box<WindowInput>,
        dev: DCompDevice,
        target: DCompTarget,
        painter: EguiPainter,
        ctx: egui::Context,
        theme: Theme,
        mon_rect: [i32; 4],
        ppp: f32,
        st: State,
        need_place: bool,
        need_focus: bool,
        cleared: bool,
    }

    impl Drop for WaitingWindow {
        fn drop(&mut self) {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    impl WaitingWindow {
        pub(super) fn new(theme: Theme) -> windows::core::Result<Self> {
            let mut input = Box::new(WindowInput::new());
            let hwnd = create_waiting_hwnd(&mut input)?;
            let dev = DCompDevice::new()?;
            let mut target = DCompTarget::new(&dev, hwnd.0 as windows_sys::Win32::Foundation::HWND, 64, 64)?;
            let mut painter = EguiPainter::new();
            let ctx = new_waiting_context(theme);
            let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
            painter.apply_textures(&dev, &mut warm.textures_delta);
            // Present one empty transparent frame on the hidden target so initial commit is ready.
            target.begin_frame(&dev, [0.0; 4]);
            let _ = target.present(&dev, false);
            Ok(Self {
                hwnd,
                input,
                dev,
                target,
                painter,
                ctx,
                theme,
                mon_rect: [0, 0, 64, 64],
                ppp: 1.0,
                st: State::default(),
                need_place: false,
                need_focus: false,
                cleared: true,
            })
        }

        pub(super) fn set_theme(&mut self, theme: Theme) {
            if self.theme != theme {
                self.theme = theme;
                apply_theme_to_context(&self.ctx, theme);
            }
        }

        pub(super) fn apply_monitor(&mut self, monitor: ([i32; 4], f32), show_window: bool) -> windows::core::Result<()> {
            let (mon_rect, _screen_dp, ppp) = monitor_screen_layout(monitor);
            self.mon_rect = mon_rect;
            self.ppp = ppp;
            self.input.ppp = ppp;
            self.input.locked_rect = Some(mon_rect);
            let [x, y, w, h] = mon_rect;
            let flags = if show_window {
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED
            } else {
                SWP_NOACTIVATE | SWP_FRAMECHANGED
            };
            unsafe {
                SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, flags)?;
            }
            if show_window {
                self.cleared = false;
            }
            self.target.resize(&self.dev, w as u32, h as u32)?;
            Ok(())
        }

        pub(super) fn hide_and_clear(&mut self) {
            self.input.reset_interaction();
            self.st.reset();
            self.need_place = false;
            self.need_focus = false;
            if self.cleared {
                return;
            }
            self.cleared = true;
            self.target.begin_frame(&self.dev, [0.0; 4]);
            let _ = self.target.present(&self.dev, false);
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            let mut clear_out = self.ctx.run_ui(
                egui::RawInput {
                    events: vec![Event::WindowFocused(false), Event::PointerGone],
                    focused: false,
                    ..Default::default()
                },
                |_| {},
            );
            self.painter.apply_textures(&self.dev, &mut clear_out.textures_delta);
        }

        pub(super) fn recreate_on_device_loss(&mut self) -> windows::core::Result<()> {
            let dev = DCompDevice::new()?;
            let [_, _, w, h] = self.mon_rect;
            let target = DCompTarget::new(&dev, self.hwnd.0 as windows_sys::Win32::Foundation::HWND, w.max(1) as u32, h.max(1) as u32)?;
            let mut painter = EguiPainter::new();
            let ctx = new_waiting_context(self.theme);
            let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
            painter.apply_textures(&dev, &mut warm.textures_delta);
            self.dev = dev;
            self.target = target;
            self.painter = painter;
            self.ctx = ctx;
            self.cleared = false;
            Ok(())
        }

        pub(super) fn show_card(&mut self, card: Value, serial: u64, now: f64) {
            let was_revealed = self.st.revealed;
            self.st.apply_card(Card { card, passive: false, serial }, now);
            if !was_revealed {
                // Frame 0 sets `shown_at` right as Frame 0 renders so entrance never jumps.
                self.st.shown_at = None;
                self.need_place = true;
                self.input.reset_interaction();
            }
            self.cleared = false;
            self.need_focus = true;
        }

        pub(super) fn begin_hide(&mut self, now: f64) {
            if self.st.card.is_none() || !self.st.revealed || self.st.shown_at.is_none() || self.theme.reduced_motion {
                self.hide_and_clear();
            } else if self.st.left_at.is_none() {
                self.st.left_at = Some(now);
            }
        }

        /// Runs one render/update step for the active card. Returns `Ok(None)` when the card closed
        /// and hid, or `Ok(Some((anim_active, repaint_delay)))` while active.
        pub(super) fn step(
            &mut self,
            bridge: &Bridge,
            shared: Option<&Arc<Shared>>,
            now_fn: impl Fn() -> f64,
            reveal_on_first_frame: bool,
        ) -> windows::core::Result<Option<(bool, Duration)>> {
            let Some(card) = self.st.card.clone() else {
                self.hide_and_clear();
                return Ok(None);
            };
            if self.dev.is_device_lost() {
                self.recreate_on_device_loss()?;
            }
            if self.need_place {
                let mon = crate::winshape::target_monitor_px().unwrap_or_else(|| fallback_monitor_px(self.hwnd));
                self.apply_monitor(mon, false)?;
                self.need_place = false;
                self.input.display_dirty = false;
            } else if self.input.display_dirty {
                self.input.display_dirty = false;
                let mon = monitor_of_hwnd(self.hwnd)
                    .or_else(crate::winshape::target_monitor_px)
                    .unwrap_or_else(|| fallback_monitor_px(self.hwnd));
                if mon.0 != self.mon_rect || (mon.1 - self.ppp).abs() > 1e-4 {
                    self.apply_monitor(mon, self.st.revealed)?;
                }
            }

            let now = now_fn();
            if self.st.left_at.is_none() && bridge.snapshot().is_some_and(|sn| overlay::is_stale(&card.card, &sn)) {
                self.st.left_at = Some(now);
                if bridge.card().is_some() {
                    bridge.close_card();
                }
            }

            let out = self.st.left_at.map(|a| ((now - a) / overlay::EXIT_SEC).clamp(0.0, 1.0) as f32);
            if out.is_some_and(|q| q >= 1.0) || (self.st.left_at.is_some() && self.theme.reduced_motion) {
                self.hide_and_clear();
                return Ok(None);
            }

            let [mon_x, mon_y, mon_w, mon_h] = self.mon_rect;
            let mut raw = egui::RawInput {
                viewport_id: ViewportId::ROOT,
                screen_rect: Some(screen_rect_dp(mon_w, mon_h, self.ppp)),
                time: Some(now),
                events: std::mem::take(&mut self.input.events),
                focused: self.input.has_focus,
                system_theme: Some(if self.theme.dark { egui::Theme::Dark } else { egui::Theme::Light }),
                ..Default::default()
            };
            let vp = raw.viewports.entry(ViewportId::ROOT).or_default();
            vp.native_pixels_per_point = Some(self.ppp);
            vp.focused = Some(self.input.has_focus);

            let mut act = None;
            let mut card_t = 0.0;
            let mut full_output = self.ctx.run_ui(raw, |ui| {
                let (t, armed) = overlay::ensure_card_started(&mut self.st, ui.ctx(), &card, now);
                card_t = t;
                let pass_out = self.st.left_at.map(|a| ((now - a) / overlay::EXIT_SEC).clamp(0.0, 1.0) as f32);
                if let Some(a) = overlay::draw_waiting_content(ui, &mut self.st, &card, bridge, now, t, armed, pass_out) {
                    act = Some(a);
                }
            });

            for cmd in std::mem::take(&mut full_output.platform_output.commands) {
                if let OutputCommand::CopyText(text) = cmd {
                    write_clipboard_text(self.hwnd, &text);
                }
            }
            let new_cursor = full_output.platform_output.cursor_icon;
            if new_cursor != self.input.cursor {
                self.input.cursor = new_cursor;
                if self.input.pointer_inside {
                    apply_cursor_icon(new_cursor);
                }
            }

            let primitives = self.ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            self.target.begin_frame(&self.dev, [0.0; 4]);
            self.painter.apply_textures(&self.dev, &mut full_output.textures_delta);
            self.painter.paint_primitives(&self.dev, self.target.size_px(), full_output.pixels_per_point, &primitives);

            if let Some(a) = act {
                if !overlay::s_bool(&card.card, "preview")
                    && let Some(sh) = shared
                {
                    overlay::run(a, &card.card, self.st.note.trim().to_owned(), sh);
                }
                self.st.left_at = Some(now);
                if bridge.card().is_some() {
                    bridge.close_card();
                }
            }

            let repaint_delay = full_output
                .viewport_output
                .get(&ViewportId::ROOT)
                .map_or(Duration::MAX, |vo| vo.repaint_delay);
            let kind = overlay::s_str(&card.card, "kind");
            let anim_active = overlay::needs_anim_repaint(card_t, self.theme.reduced_motion, self.st.left_at.is_some(), false, kind)
                || repaint_delay <= Duration::from_millis(16);

            let first_reveal = !self.st.revealed;
            if first_reveal {
                let _ = self.target.present(&self.dev, false);
                self.st.revealed = true;
                self.st.window_focused = true;
                if reveal_on_first_frame {
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            Some(HWND_TOPMOST),
                            mon_x,
                            mon_y,
                            mon_w,
                            mon_h,
                            SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                        );
                        let _ = SetForegroundWindow(self.hwnd);
                        let _ = SetFocus(Some(self.hwnd));
                    }
                    self.input.has_focus = unsafe { GetFocus() == self.hwnd || GetForegroundWindow() == self.hwnd };
                }
                self.need_focus = false;
            } else {
                if self.need_focus {
                    self.need_focus = false;
                    if reveal_on_first_frame {
                        unsafe {
                            let _ = SetWindowPos(
                                self.hwnd,
                                Some(HWND_TOPMOST),
                                mon_x,
                                mon_y,
                                mon_w,
                                mon_h,
                                SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                            );
                            let _ = SetForegroundWindow(self.hwnd);
                            let _ = SetFocus(Some(self.hwnd));
                        }
                        self.input.has_focus = unsafe { GetFocus() == self.hwnd || GetForegroundWindow() == self.hwnd };
                    }
                }
                let sync = anim_active && reveal_on_first_frame;
                if !self.target.present(&self.dev, sync) && sync {
                    return Ok(Some((false, Duration::from_millis(16))));
                }
            }

            if self.st.left_at.is_some() && self.theme.reduced_motion {
                self.hide_and_clear();
                return Ok(None);
            }

            Ok(Some((anim_active, repaint_delay)))
        }

        #[cfg(test)]
        pub(super) fn hwnd(&self) -> HWND {
            self.hwnd
        }

        #[cfg(test)]
        pub(super) fn state(&self) -> &State {
            &self.st
        }

        #[cfg(test)]
        pub(super) fn mon_rect(&self) -> [i32; 4] {
            self.mon_rect
        }

        #[cfg(test)]
        pub(super) fn target_size_px(&self) -> [u32; 2] {
            self.target.size_px()
        }

        #[cfg(test)]
        pub(super) fn has_pending_work(&self) -> bool {
            self.input.has_pending_work()
        }

        #[cfg(test)]
        pub(super) fn is_cleared(&self) -> bool {
            self.cleared
        }

        #[cfg(test)]
        pub(super) fn wait_for_wake_test(&mut self, wake_on_input: bool, timeout: Duration) {
            let evt = unsafe { sys_create_event(std::ptr::null(), 0, 0, std::ptr::null()) };
            let mb = Mailbox {
                input: Mutex::new(SharedInput {
                    cmds: VecDeque::new(),
                    theme: None,
                    bridge: None,
                    shared: None,
                }),
                wake_event: evt as isize,
            };
            wait_for_wake(&mb, &mut self.input, wake_on_input, Some(Instant::now() + timeout));
        }
    }

    fn run_thread(mb: Arc<Mailbox>) {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        crate::widgets::doodle::prewarm();
        let epoch = Instant::now();
        let initial_theme = {
            let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            g.theme.unwrap_or_else(|| Theme::new(ColorScheme::baseline(true), true).with_reduced_motion(nikgob_md3e::system::reduced_motion()))
        };
        let mut win = match WaitingWindow::new(initial_theme) {
            Ok(w) => w,
            Err(err) => {
                log::error!("waiting DComp init failed: {err:?}");
                return;
            }
        };

        let mut bridge: Option<Arc<Bridge>> = None;
        let mut shared: Option<Arc<Shared>> = None;

        loop {
            drain_messages();
            let mut cmds = VecDeque::new();
            let mut next_theme = None;
            {
                let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(t) = g.theme {
                    next_theme = Some(t);
                }
                if let Some(b) = &g.bridge {
                    bridge = Some(b.clone());
                }
                if let Some(s) = &g.shared {
                    shared = Some(s.clone());
                }
                std::mem::swap(&mut cmds, &mut g.cmds);
            }
            if let Some(t) = next_theme {
                win.set_theme(t);
            }

            let now = epoch.elapsed().as_secs_f64();
            for cmd in cmds {
                match cmd {
                    Cmd::Show { card, serial } => win.show_card(card, serial, now),
                    Cmd::Hide => win.begin_hide(now),
                    Cmd::SyncState => {}
                }
            }

            let Some(b) = bridge.as_ref() else {
                wait_for_wake(&mb, &mut win.input, false, None);
                continue;
            };
            if shared.is_none() {
                shared = b.shared();
            }

            if win.st.card.is_none() {
                win.hide_and_clear();
                let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if g.cmds.is_empty() {
                    WAITING_ACTIVE.store(false, Ordering::Relaxed);
                    b.waiting_visible.store(false, Ordering::Relaxed);
                }
                drop(g);
                wait_for_wake(&mb, &mut win.input, false, None);
                continue;
            }

            match win.step(b, shared.as_ref(), || epoch.elapsed().as_secs_f64(), true) {
                Ok(None) => {
                    let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                    if g.cmds.is_empty() {
                        WAITING_ACTIVE.store(false, Ordering::Relaxed);
                        b.waiting_visible.store(false, Ordering::Relaxed);
                    }
                    drop(g);
                    wait_for_wake(&mb, &mut win.input, false, None);
                }
                Ok(Some((true, _))) => {
                    drain_messages();
                    if has_pending_cmd(&mb) {
                        continue;
                    }
                }
                Ok(Some((false, repaint_delay))) => {
                    let deadline = if repaint_delay == Duration::MAX {
                        None
                    } else {
                        let clamped = repaint_delay.min(Duration::from_secs(3600));
                        Some(Instant::now() + clamped)
                    };
                    wait_for_wake(&mb, &mut win.input, true, deadline);
                }
                Err(err) => {
                    log::warn!("waiting render step failed: {err:?}");
                    win.hide_and_clear();
                    let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                    if g.cmds.is_empty() {
                        WAITING_ACTIVE.store(false, Ordering::Relaxed);
                        b.waiting_visible.store(false, Ordering::Relaxed);
                    }
                    drop(g);
                    wait_for_wake(&mb, &mut win.input, false, Some(Instant::now() + Duration::from_millis(100)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::input::*;
    use crate::overlay;

    #[test]
    fn win32_vk_maps_navigation_editing_letters_and_function_keys() {
        use egui::Key;

        assert_eq!(vk_to_egui_key(0x0D), Some(Key::Enter));
        assert_eq!(vk_to_egui_key(0x1B), Some(Key::Escape));
        assert_eq!(vk_to_egui_key(0x09), Some(Key::Tab));
        assert_eq!(vk_to_egui_key(0x08), Some(Key::Backspace));
        assert_eq!(vk_to_egui_key(0x2E), Some(Key::Delete));
        assert_eq!(vk_to_egui_key(0x25), Some(Key::ArrowLeft));
        assert_eq!(vk_to_egui_key(0x26), Some(Key::ArrowUp));
        assert_eq!(vk_to_egui_key(0x27), Some(Key::ArrowRight));
        assert_eq!(vk_to_egui_key(0x28), Some(Key::ArrowDown));
        assert_eq!(vk_to_egui_key(0x24), Some(Key::Home));
        assert_eq!(vk_to_egui_key(0x23), Some(Key::End));
        assert_eq!(vk_to_egui_key(0x21), Some(Key::PageUp));
        assert_eq!(vk_to_egui_key(0x22), Some(Key::PageDown));
        assert_eq!(vk_to_egui_key(0x41), Some(Key::A));
        assert_eq!(vk_to_egui_key(0x43), Some(Key::C));
        assert_eq!(vk_to_egui_key(0x56), Some(Key::V));
        assert_eq!(vk_to_egui_key(0x58), Some(Key::X));
        assert_eq!(vk_to_egui_key(0x59), Some(Key::Y));
        assert_eq!(vk_to_egui_key(0x5A), Some(Key::Z));
        assert_eq!(vk_to_egui_key(0x70), Some(Key::F1));
        assert_eq!(vk_to_egui_key(0x7B), Some(Key::F12));
        assert_eq!(vk_to_egui_key(0xFF), None);
    }

    #[test]
    fn wm_char_handles_cyrillic_surrogates_controls_and_ctrl_chords() {
        let mut pending = None;
        // Latin + Cyrillic text.
        assert_eq!(decode_wm_char(&mut pending, b'A' as u16, false), Some('A'));
        assert_eq!(decode_wm_char(&mut pending, 'Я' as u16, false), Some('Я'));
        assert_eq!(decode_wm_char(&mut pending, 'ё' as u16, false), Some('ё'));
        // UTF-16 surrogate pair for U+1F600 ('😀'): 0xD83D 0xDE00.
        assert_eq!(decode_wm_char(&mut pending, 0xD83D, false), None);
        assert_eq!(pending, Some(0xD83D));
        assert_eq!(decode_wm_char(&mut pending, 0xDE00, false), Some('😀'));
        assert_eq!(pending, None);
        // Orphan low surrogate is ignored.
        assert_eq!(decode_wm_char(&mut pending, 0xDE00, false), None);
        // Control chars (< 0x20, DEL 0x7F) and Ctrl-chorded chars are skipped.
        assert_eq!(decode_wm_char(&mut pending, 0x0D, false), None);
        assert_eq!(decode_wm_char(&mut pending, 0x03, false), None);
        assert_eq!(decode_wm_char(&mut pending, 0x7F, false), None);
        assert_eq!(decode_wm_char(&mut pending, b'c' as u16, true), None);
    }

    #[test]
    fn clipboard_utf16_roundtrips_cyrillic_and_crlf() {
        let src = "тест строка\nвторая строка";
        let encoded = encode_clipboard_utf16(src);
        assert_eq!(encoded.last().copied(), Some(0));
        let decoded = decode_clipboard_utf16(&encoded).expect("decoded");
        assert_eq!(decoded, src);
        assert_eq!(decode_clipboard_utf16(&[0]), None);
    }

    #[test]
    fn monitor_full_rect_layout_scales_and_translates_signed_coords() {
        let (rect, dp, ppp) = monitor_screen_layout(([-1920, 0, 1920, 1080], 1.5));
        assert_eq!(rect, [-1920, 0, 1920, 1080]);
        assert!((dp.x - 1280.0).abs() < 1e-4);
        assert!((dp.y - 720.0).abs() < 1e-4);
        assert!((ppp - 1.5).abs() < 1e-4);

        let sr = screen_rect_dp(1920, 1080, 1.5);
        assert_eq!(sr.min, egui::Pos2::ZERO);
        assert!((sr.width() - 1280.0).abs() < 1e-4);
        assert!((sr.height() - 720.0).abs() < 1e-4);

        // Signed negative mouse coordinates from capture.
        let lp = (((-24i16 as u16) as usize) << 16) | ((150i16 as u16) as usize);
        let pos = client_pos_dp(lp as isize, 1.5);
        assert!((pos.x - 100.0).abs() < 1e-4);
        assert!((pos.y + 16.0).abs() < 1e-4);
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn waiting_window_styles_dcomp_render_resize_hide_and_stale_autoclose() {
        use std::sync::Arc;

        use clockmanage_backend::{Host, Snapshot, UpdateStatus};
        use clockmanage_backend::app::Meta;
        use clockmanage_backend::mcp_server::McpStatus;
        use clockmanage_backend::phone_server::PhoneStatus;
        use clockmanage_core::config::{SchemeVariant, ThemeMode};
        use clockmanage_core::day::DayState;
        use nikgob_md3e::{ColorScheme, Theme};
        use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, HTCLIENT, IsWindowVisible, SendMessageW, WM_CLOSE, WM_NCCALCSIZE, WM_NCHITTEST,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        };

        use super::win::WaitingWindow;
        use crate::host::Bridge;

        fn test_snap(phase_kind: &str, waiting_ms: i64) -> Snapshot {
            let cfg = clockmanage_core::Config::default();
            let day = DayState::new(0, &cfg);
            let mut view = clockmanage_core::view::build(&day, &cfg, 0);
            view.phase.kind = phase_kind.into();
            view.phase.waiting_ms = waiting_ms;
            Snapshot {
                view,
                meta: Meta {
                    admin: false,
                    version: "test",
                    mcp: McpStatus::default(),
                    phone: PhoneStatus::default(),
                    blocker_error: None,
                    blocking_applied: false,
                    store_error: None,
                    unmanaged_browser: None,
                    sound: false,
                    overlay: true,
                    break_access: false,
                    break_access_parts: false,
                    emergency_min: 10,
                    lunch_min: 30,
                    segments: vec![],
                    seed: "#2E7D32".into(),
                    theme_mode: ThemeMode::System,
                    variant: SchemeVariant::TonalSpot,
                    mini_contrast: false,
                    data_dir: String::new(),
                    tz_offset_min: 0,
                    tz: None,
                    lang: "ru",
                    update: UpdateStatus::default(),
                    meals: false,
                    sport: false,
                },
            }
        }

        let theme = Theme::new(ColorScheme::baseline(false), false);
        let mut win = WaitingWindow::new(theme).expect("WaitingWindow::new");
        let hwnd = win.hwnd();
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(style & WS_POPUP.0, 0);
        let want_ex = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOREDIRECTIONBITMAP.0;
        assert_eq!(ex & want_ex, want_ex);
        assert_eq!(ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0), 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCCALCSIZE, Some(WPARAM(1)), Some(LPARAM(0))).0 }, 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0))).0 }, 0);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(0))).0 }, HTCLIENT as isize);

        // Apply monitor rect and resize target cleanly without flashing onto screen in tests.
        let ([mx, my, mw, mh], scale) = crate::winshape::target_monitor_px().unwrap_or(([0, 0, 1280, 720], 1.0));
        win.apply_monitor(([mx, my, mw, mh], scale), false).expect("apply_monitor");
        assert_eq!(win.mon_rect(), [mx, my, mw, mh]);
        assert_eq!(win.target_size_px(), [mw as u32, mh as u32]);
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut wr).expect("GetWindowRect");
            GetClientRect(hwnd, &mut cr).expect("GetClientRect");
        }
        assert_eq!([wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top], [mx, my, mw, mh]);
        assert_eq!([cr.right - cr.left, cr.bottom - cr.top], [mw, mh]);

        // Set up Bridge with an "await" snapshot and show a non-preview "await" card.
        let bridge = Arc::new(Bridge::default());
        let host = crate::host::EguiHost {
            bridge: bridge.clone(),
            tray: Default::default(),
            demo: true,
        };
        host.state(&test_snap("await", 6200));

        let card = json!({
            "kind": "await",
            "title": "Математика",
            "text": "часть 2 из 2",
            "action": "Начать"
        });
        win.show_card(card, 1, 10.0);
        let step0 = win.step(&bridge, None, || 10.0, false).expect("step0").expect("active");
        assert!(step0.0, "entrance animation must be active at t=0");
        assert!(win.state().revealed);
        assert_eq!(win.state().shown_at, Some(10.0));
        assert!(win.state().height > 0.0);

        // Resize to a different monitor geometry and render another frame cleanly.
        win.apply_monitor(([mx, my, 800, 600], 1.0), false).expect("resize");
        assert_eq!(win.target_size_px(), [800, 600]);
        let step1 = win.step(&bridge, None, || 10.5, false).expect("step1").expect("active");
        assert!(step1.0);

        // During the doodle's ringing burst (t = 2.5s), VSync stays active.
        let step_ring = win.step(&bridge, None, || 12.5, false).expect("step_ring").expect("ringing");
        assert!(step_ring.0, "doodle ringing burst animates at VSync");

        // Once settled past entrance and ringing bursts (t = 5.0s, right after a boil tick at 15.02),
        // one settling pass flushes egui's outstanding repaint flag and the next frame rests via sleep (> 16ms).
        let _ = win.step(&bridge, None, || 15.025, false).expect("settle").expect("settling");
        let step_rest = win.step(&bridge, None, || 15.03, false).expect("step_rest").expect("resting");
        assert!(!step_rest.0, "resting card must sleep instead of spinning at VSync");
        assert!(step_rest.1 > std::time::Duration::from_millis(16));
        assert!(step_rest.1 > std::time::Duration::from_millis(16));

        // Backend transitions from "await" to "work": sync_state triggers stale auto-close.
        host.state(&test_snap("work", 0));
        let step2 = win.step(&bridge, None, || 10.6, false).expect("step2").expect("leaving");
        assert!(step2.0, "exit animation active while leaving");
        assert!(win.state().left_at.is_some());

        // Past EXIT_SEC -> clear [0;4], SW_HIDE, State reset.
        let done = win.step(&bridge, None, || 10.6 + overlay::EXIT_SEC + 0.02, false).expect("step_done");
        assert!(done.is_none());
        assert!(win.state().card.is_none());
        assert!(!win.state().revealed);
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        // Wake card ignores Escape and blocks WM_CLOSE.
        host.state(&test_snap("segment", 0));
        let wake_card = json!({
            "kind": "wake",
            "title": "Просыпайся",
            "text": "Сон закончился",
            "action": "Встал"
        });
        win.show_card(wake_card.clone(), 2, 20.0);
        let step_wake = win.step(&bridge, None, || 20.0, false).expect("wake step").expect("active");
        assert!(step_wake.0, "wake card pulses continuously");
        win.begin_hide(20.1);
        assert_eq!(win.state().left_at, Some(20.1));
        assert!(win.step(&bridge, None, || 20.15, false).expect("wake leaving").is_some());
        assert!(win.step(&bridge, None, || 20.1 + overlay::EXIT_SEC + 0.02, false).expect("wake hidden").is_none());
        assert!(win.state().card.is_none());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        // Reduced motion closes immediately on begin_hide.
        win.set_theme(theme.with_reduced_motion(true));
        win.show_card(wake_card, 3, 25.0);
        assert!(win.step(&bridge, None, || 25.0, false).expect("reduced show").is_some());
        win.begin_hide(25.1);
        assert!(win.state().card.is_none());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        // Bridge::waiting_visible counts toward EguiHost::overlay_visible.
        assert!(!host.overlay_visible());
        bridge.waiting_visible.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(host.overlay_visible());
        bridge.waiting_visible.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(!host.overlay_visible());
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn hidden_waiting_does_not_spin_on_display_or_dpi_change() {
        use std::time::{Duration, Instant};

        use nikgob_md3e::{ColorScheme, Theme};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DISPLAYCHANGE, WM_DPICHANGED};

        use super::win::WaitingWindow;

        let theme = Theme::new(ColorScheme::baseline(false), false);
        let mut win = WaitingWindow::new(theme).expect("WaitingWindow::new");
        let hwnd = win.hwnd();
        assert!(win.is_cleared());

        unsafe {
            let _ = SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(LPARAM(0)));
            let _ = SendMessageW(hwnd, WM_DPICHANGED, Some(WPARAM((96 << 16) | 96)), Some(LPARAM(0)));
        }
        assert!(win.has_pending_work());

        // When a card is visible (`wake_on_input = true`), display/DPI changes wake immediately.
        let t0 = Instant::now();
        win.wait_for_wake_test(true, Duration::from_millis(200));
        assert!(t0.elapsed() < Duration::from_millis(50), "visible waiting wait should wake on display change ({:?})", t0.elapsed());

        // When hidden (`wake_on_input = false`), wait sleeps until timeout and clears stale input.
        let t1 = Instant::now();
        win.wait_for_wake_test(false, Duration::from_millis(45));
        assert!(t1.elapsed() >= Duration::from_millis(25), "hidden waiting wait returned immediately ({:?})", t1.elapsed());
        assert!(!win.has_pending_work());

        // hide_and_clear also clears display_dirty and keeps the window marked cleared.
        unsafe {
            let _ = SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(LPARAM(0)));
        }
        assert!(win.has_pending_work());
        win.hide_and_clear();
        assert!(!win.has_pending_work());
        assert!(win.is_cleared());
    }
}
