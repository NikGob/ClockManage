//! Windows: the mini timer's and a passive card's windows take the shape of what they show.
//!
//! A see-through GL window is not reliable on Windows (on some drivers its clear parts come
//! out black), so these windows don't rely on it: the window itself is cut to the rounded
//! card with a window region, and Windows 11's own border and corner rounding are turned off.
//! Elsewhere this does nothing: the windows are see-through there.

// The Win32 calls below.
#![allow(unsafe_code)]

use egui::Rect;

/// Cut the window titled `title` (one of ours) to `shape` — a rect in the window's points and
/// its corner radius — or give it its whole area back with `None`.
#[cfg(windows)]
pub fn clip(ctx: &egui::Context, title: &str, shape: Option<(Rect, f32)>) {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;

    /// Per window: its handle and the region last set (physical pixels).
    static DONE: Mutex<Option<HashMap<String, (isize, Option<[i32; 5]>)>>> = Mutex::new(None);

    let ppp = ctx.pixels_per_point();
    let want = shape.map(|(r, radius)| {
        let px = |v: f32| (v * ppp).round() as i32;
        [px(r.left()), px(r.top()), px(r.right()), px(r.bottom()), px(radius * 2.0)]
    });
    let mut g = DONE.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    let known = map.get(title).copied().filter(|(h, _)| unsafe { IsWindow(*h as HWND) } != 0);
    let (hwnd, last) = match known {
        Some(k) => k,
        None => {
            let Some(h) = find(title) else { return };
            // No border and no corner rounding from Windows 11: the shape is ours.
            const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
            const DWMWA_BORDER_COLOR: u32 = 34;
            let no_round: u32 = 1;
            let no_color: u32 = 0xFFFF_FFFE;
            unsafe {
                DwmSetWindowAttribute(h as HWND, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const no_round).cast(), 4);
                DwmSetWindowAttribute(h as HWND, DWMWA_BORDER_COLOR, (&raw const no_color).cast(), 4);
            }
            (h, Some([0; 5]))
        }
    };
    if last == want {
        map.insert(title.to_owned(), (hwnd, last));
        return;
    }
    unsafe {
        match want {
            // The window owns the region from here on.
            Some([l, t, r, b, d]) => {
                let rgn = CreateRoundRectRgn(l, t, r + 1, b + 1, d, d);
                SetWindowRgn(hwnd as HWND, rgn, 1);
            }
            None => {
                SetWindowRgn(hwnd as HWND, std::ptr::null_mut(), 1);
            }
        }
    }
    map.insert(title.to_owned(), (hwnd, want));
}

/// The top-level window of this process with this title.
#[cfg(windows)]
fn find(title: &str) -> Option<isize> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId};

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

#[cfg(not(windows))]
pub fn clip(_ctx: &egui::Context, _title: &str, _shape: Option<(Rect, f32)>) {}
