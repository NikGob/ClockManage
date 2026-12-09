//! Persists UI spatial state (main window geometry, mini-timer placement, last Log tab) in a
//! separate `window.json` inside the data folder so dragging a window never triggers config saves,
//! lock checks, or phone syncs.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use egui::{Pos2, Rect, Vec2, pos2};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WindowState {
    pub main_pos: Option<[f32; 2]>,
    pub main_size: Option<[f32; 2]>,
    pub mini_pos: Option<[f32; 2]>,
    pub mini_open: bool,
    pub log_tab: u8,
}

struct Store {
    path: Option<PathBuf>,
    state: WindowState,
}

static CELL: OnceLock<Mutex<Store>> = OnceLock::new();

fn cell() -> &'static Mutex<Store> {
    CELL.get_or_init(|| Mutex::new(Store { path: None, state: WindowState::default() }))
}

/// Initialize from `data_dir/window.json`. In demo or offscreen screenshot runs, passes `None` so
/// previews never touch or read the real user's window layout.
pub fn init(path: Option<PathBuf>) {
    let loaded = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<WindowState>(&s).ok())
        .unwrap_or_default();
    let mut g = cell().lock().unwrap_or_else(|e| e.into_inner());
    g.path = path;
    g.state = loaded;
}

pub fn get() -> WindowState {
    cell().lock().unwrap_or_else(|e| e.into_inner()).state.clone()
}

/// Update fields in memory and persist asynchronously if anything changed.
pub fn update(f: impl FnOnce(&mut WindowState)) {
    let path = {
        let mut g = cell().lock().unwrap_or_else(|e| e.into_inner());
        let before = g.state.clone();
        f(&mut g.state);
        if g.state == before {
            return;
        }
        g.path.clone()
    };
    if let Some(p) = path {
        std::thread::spawn(move || {
            // One write at a time, each of the state as it is by then: the latest always lands
            // last, whatever order the threads run in.
            static WRITER: Mutex<()> = Mutex::new(());
            let _w = WRITER.lock().unwrap_or_else(|e| e.into_inner());
            let snapshot = get();
            if let Ok(text) = serde_json::to_string_pretty(&snapshot) {
                let _ = clockmanage_backend::store::write_atomic(&p, &text);
            }
        });
    }
}

/// Clamp a saved outer position + size inside `screen` so unplugging a secondary monitor never
/// strands a window off-screen.
pub fn clamp_to_screen(pos: Pos2, size: Vec2, screen: Rect) -> Pos2 {
    let min_x = screen.left();
    let max_x = (screen.right() - size.x.min(screen.width())).max(min_x);
    let min_y = screen.top();
    let max_y = (screen.bottom() - size.y.min(screen.height())).max(min_y);
    pos2(pos.x.clamp(min_x, max_x), pos.y.clamp(min_y, max_y))
}

/// Sanitize a saved main window size to reasonable bounds.
pub fn clamp_main_size(sz: [f32; 2]) -> [f32; 2] {
    [sz[0].clamp(460.0, 2400.0), sz[1].clamp(560.0, 1600.0)]
}

pub fn saved_mini_pos(screen: Option<Rect>, size: Vec2) -> Option<Pos2> {
    let [x, y] = get().mini_pos?;
    let p = pos2(x, y);
    Some(match screen {
        Some(r) => clamp_to_screen(p, size, r),
        None => p,
    })
}

pub fn saved_main_pos(screen: Rect, size: Vec2) -> Option<Pos2> {
    let [x, y] = get().main_pos?;
    // Ignore obviously parked coordinates from previous versions.
    if x < -10_000.0 || y < -10_000.0 {
        return None;
    }
    Some(clamp_to_screen(pos2(x, y), size, screen))
}

pub fn saved_main_size() -> Option<[f32; 2]> {
    get().main_size.map(clamp_main_size)
}

pub fn record_main_geometry(pos: Pos2, size: Vec2) {
    if pos.x < -10_000.0 || pos.y < -10_000.0 || size.x < 400.0 || size.y < 500.0 {
        return;
    }
    // Round to whole points so sub-pixel jitter never writes.
    let p = [pos.x.round(), pos.y.round()];
    let s = clamp_main_size([size.x.round(), size.y.round()]);
    update(|st| {
        st.main_pos = Some(p);
        st.main_size = Some(s);
    });
}

pub fn record_mini(pos: Option<Pos2>, open: bool) {
    update(|st| {
        st.mini_open = open;
        if let Some(p) = pos {
            if p.x > -10_000.0 && p.y > -10_000.0 {
                st.mini_pos = Some([p.x.round(), p.y.round()]);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn clamps_offscreen_window_into_monitor() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let p = clamp_to_screen(pos2(2600.0, -200.0), vec2(320.0, 120.0), screen);
        assert_eq!(p, pos2(1600.0, 0.0));
    }
}
