//! Window management: main window, the always-on-top mini timer, the alarm overlay, tray; and
//! the backend's `Host` on top of them.

use std::sync::{Arc, Mutex};

use clockmanage_backend::{Host, Shared, Snapshot, TrayView, UiEvent};
use clockmanage_core::i18n::tr;
use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WindowEvent, Wry};
use tauri_plugin_notification::NotificationExt;

#[derive(Clone)]
pub struct TrayItems {
    pub open: MenuItem<Wry>,
    pub mini: MenuItem<Wry>,
    pub action: MenuItem<Wry>,
    pub quit: MenuItem<Wry>,
}

pub struct TauriHost {
    pub app: AppHandle,
    /// Built after the backend starts (its menu acts on the shared state).
    pub tray: Arc<Mutex<Option<TrayItems>>>,
    /// Monitor rect the overlay was last stretched over (resizing a WebView is slow: only on change).
    overlay_rect: Mutex<Option<(i32, i32, u32, u32)>>,
}

impl TauriHost {
    pub fn new(app: AppHandle, tray: Arc<Mutex<Option<TrayItems>>>) -> Self {
        Self { app, tray, overlay_rect: Mutex::new(None) }
    }

    fn visible(&self, label: &str) -> bool {
        self.app.get_webview_window(label).is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
    }
}

impl Host for TauriHost {
    fn state(&self, snap: &Snapshot) {
        let _ = self.app.emit("state", snap);
    }

    fn event(&self, ev: UiEvent) {
        let _ = match ev {
            UiEvent::Config => self.app.emit("config", ()),
            UiEvent::Meals => self.app.emit("meals", ()),
            UiEvent::Sport => self.app.emit("sport", ()),
            UiEvent::Iphone => self.app.emit("iphone", ()),
            UiEvent::Agent { title, text } => self.app.emit("agent", json!({ "title": title, "text": text })),
        };
    }

    fn notify(&self, title: &str, body: &str) {
        let _ = self.app.notification().builder().title(title).body(body).show();
    }

    fn show_overlay(&self, card: &Value, passive: bool) {
        let Some(w) = self.app.get_webview_window("overlay") else { return };
        if let Ok(Some(m)) = w.current_monitor().or_else(|_| w.primary_monitor()) {
            let rect = (m.position().x, m.position().y, m.size().width, m.size().height);
            let mut last = self.overlay_rect.lock().unwrap_or_else(|e| e.into_inner());
            if *last != Some(rect) {
                let _ = w.set_position(PhysicalPosition::new(rect.0, rect.1));
                let _ = w.set_size(PhysicalSize::new(rect.2, rect.3));
                *last = Some(rect);
            }
        }
        // Passive notices never steal focus or clicks from whatever the user is doing.
        let _ = w.set_focusable(!passive);
        let _ = w.set_always_on_top(true);
        // Visible first, then the content: a hidden WebView2 holds animation frames back, so
        // rendering into it first made the card appear late.
        let _ = w.show();
        // Only once shown: GTK has no window to make click-through before (tao panics on Linux).
        let _ = w.set_ignore_cursor_events(passive);
        let _ = self.app.emit_to("overlay", "overlay", card);
        if !passive {
            let _ = w.set_focus();
        }
    }

    fn hide_overlay(&self) {
        hide_overlay(&self.app);
    }

    fn overlay_visible(&self) -> bool {
        self.app.get_webview_window("overlay").is_some_and(|w| w.is_visible().unwrap_or(false))
    }

    fn main_visible(&self) -> bool {
        self.visible("main")
    }

    fn show_main(&self) {
        show_main(&self.app);
    }

    fn tray(&self, prev: Option<&TrayView>, next: &TrayView) {
        // Menu setters called off the main thread wait for the main thread, and every one of
        // them a second held the timer whenever the window was busy (dragged, drawing). So only
        // what changed is set, all at once on the main thread, and nobody waits for it. No lock
        // may be held across the setters either: the ticker holding `tray` while waiting for the
        // main thread, and a command waiting for `tray` there, froze the whole app.
        let Some(items) = self.tray.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let (prev, next) = (prev.cloned(), next.clone());
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            let prev = prev.as_ref();
            if prev.map(|p| &p.open) != Some(&next.open) {
                let _ = items.open.set_text(&next.open);
            }
            if prev.map(|p| &p.mini) != Some(&next.mini) {
                let _ = items.mini.set_text(&next.mini);
            }
            if prev.map(|p| &p.action) != Some(&next.action) {
                let _ = items.action.set_text(&next.action);
            }
            if prev.map(|p| p.enabled) != Some(next.enabled) {
                let _ = items.action.set_enabled(next.enabled);
            }
            if prev.map(|p| &p.quit) != Some(&next.quit) {
                let _ = items.quit.set_text(&next.quit);
            }
            if prev.map(|p| p.quit_enabled) != Some(next.quit_enabled) {
                let _ = items.quit.set_enabled(next.quit_enabled);
            }
            if prev.map(|p| &p.tip) != Some(&next.tip) {
                if let Some(t) = app.tray_by_id("main") {
                    let _ = t.set_tooltip(Some(&next.tip));
                }
            }
        });
    }
}

pub fn hide_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

pub fn toggle_mini(app: &AppHandle) {
    let Some(w) = app.get_webview_window("mini") else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        let _ = app.emit("mini", false);
        return;
    }
    // First show: top-right corner of the current monitor.
    if w.outer_position().map(|p| p.x <= 0 && p.y <= 0).unwrap_or(true) {
        if let (Ok(Some(m)), Ok(size)) = (w.current_monitor(), w.outer_size()) {
            let scale = m.scale_factor();
            let margin = (24.0 * scale) as i32;
            let x = m.position().x + m.size().width as i32 - size.width as i32 - margin;
            let y = m.position().y + (48.0 * scale) as i32;
            let _ = w.set_position(PhysicalPosition::new(x, y));
        }
    }
    let _ = w.show();
    let _ = w.set_always_on_top(true);
    let _ = app.emit("mini", true);
}

/// Closing a window only hides it; the app lives in the tray.
pub fn install_close_handlers(app: &AppHandle) {
    for label in ["main", "mini", "overlay"] {
        if let Some(w) = app.get_webview_window(label) {
            let w2 = w.clone();
            let app2 = app.clone();
            w.on_window_event(move |e| {
                if let WindowEvent::CloseRequested { api, .. } = e {
                    api.prevent_close();
                    let _ = w2.hide();
                    if w2.label() == "mini" {
                        let _ = app2.emit("mini", false);
                    }
                }
            });
        }
    }
}

pub fn try_quit(app: &AppHandle, shared: &Arc<Shared>) {
    match shared.quit() {
        Ok(()) => app.exit(0),
        Err(body) => {
            shared.notify(tr("tray_cant_quit"), &body);
            show_main(app);
        }
    }
}

pub fn build_tray(app: &AppHandle, shared: Arc<Shared>, cell: &Mutex<Option<TrayItems>>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", tr("app_open"), true, None::<&str>)?;
    let mini = MenuItem::with_id(app, "mini", tr("app_mini_timer"), true, None::<&str>)?;
    let action = MenuItem::with_id(app, "action", tr("app_start_day"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", tr("app_quit"), true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&action, &sep1, &open, &mini, &sep2, &quit])?;
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(TrayItems { open, mini, action, quit });
    // Everything set again once the items exist.
    *shared.tray.lock().unwrap_or_else(|e| e.into_inner()) = None;

    let s2 = shared.clone();
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("ClockManage")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, e| match e.id.as_ref() {
            "open" => show_main(app),
            "mini" => toggle_mini(app),
            "action" => {
                if let Err(err) = clockmanage_backend::app::primary_action(&s2) {
                    eprintln!("tray action: {err}");
                }
            }
            "quit" => try_quit(app, &s2),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                toggle_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
