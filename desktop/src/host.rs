//! The backend's [`Host`] on egui: what the backend says is kept here, and the windows read it
//! on their next frame. Nothing here waits for the UI thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use clockmanage_backend::{Host, Shared, Snapshot, TrayView, UiEvent};
use serde_json::Value;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The full-screen card the backend asked for.
#[derive(Clone, Debug)]
pub struct Card {
    pub card: Value,
    /// Click-through, never focused ("Nope", a break notice).
    pub passive: bool,
    /// A new card: it animates in and takes focus once.
    pub serial: u64,
}

#[derive(Default)]
pub struct Bridge {
    snap: Mutex<Option<Snapshot>>,
    /// Counts the states the backend sent: the windows see a new one by it.
    version: AtomicU64,
    events: Mutex<Vec<UiEvent>>,
    card: Mutex<Option<Card>>,
    serial: Mutex<u64>,
    /// Set by the windows each frame.
    pub main_visible: AtomicBool,
    pub overlay_visible: AtomicBool,
    pub passive_visible: AtomicBool,
    pub waiting_visible: AtomicBool,
    pub mini_open: AtomicBool,
    pub overlay_needs_snap: AtomicBool,
    show_main: AtomicBool,
    toggle_main: AtomicBool,
    toggle_mini: AtomicBool,
    ctx: Mutex<Option<egui::Context>>,
    shared: Mutex<Option<Arc<Shared>>>,
}

impl Bridge {
    /// The windows' context: every change repaints them.
    pub fn attach(&self, ctx: &egui::Context) {
        *lock(&self.ctx) = Some(ctx.clone());
    }

    pub fn set_shared(&self, shared: Arc<Shared>) {
        *lock(&self.shared) = Some(shared);
    }

    pub fn shared(&self) -> Option<Arc<Shared>> {
        lock(&self.shared).clone()
    }

    pub fn wake(&self) {
        if let Some(c) = lock(&self.ctx).as_ref() {
            c.request_repaint();
        }
    }

    pub fn wake_of(&self, id: egui::ViewportId) {
        if let Some(c) = lock(&self.ctx).as_ref() {
            c.request_repaint_of(id);
        }
    }

    /// The latest state (`None` until the backend sent one).
    pub fn snapshot(&self) -> Option<Snapshot> {
        lock(&self.snap).clone()
    }

    /// The active UI theme from the attached egui context, if ready.
    pub fn theme(&self) -> Option<nikgob_md3e::Theme> {
        let ctx = lock(&self.ctx).clone()?;
        Some(nikgob_md3e::Theme::get(&ctx))
    }

    /// Goes up with every state the backend sends.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn take_events(&self) -> Vec<UiEvent> {
        std::mem::take(&mut *lock(&self.events))
    }

    pub fn card(&self) -> Option<Card> {
        lock(&self.card).clone()
    }

    /// The card window was closed (hidden) by a press on it.
    pub fn close_card(&self) {
        *lock(&self.card) = None;
        self.wake();
    }

    pub fn take_show_main(&self) -> bool {
        self.show_main.swap(false, Ordering::Relaxed)
    }

    /// Another launch or the tray asks for the main window.
    pub fn ask_show_main(&self) {
        self.show_main.store(true, Ordering::Relaxed);
        self.wake();
    }

    /// A left click on the tray item on Linux: show the window, or hide it when it is up.
    pub fn ask_toggle_main(&self) {
        self.toggle_main.store(true, Ordering::Relaxed);
        self.wake();
    }

    pub fn take_toggle_main(&self) -> bool {
        self.toggle_main.swap(false, Ordering::Relaxed)
    }

    /// The mini timer on or off (the tray, the main window's button).
    pub fn ask_toggle_mini(&self) {
        self.toggle_mini.store(true, Ordering::Relaxed);
        self.wake();
    }

    pub fn take_toggle_mini(&self) -> bool {
        self.toggle_mini.swap(false, Ordering::Relaxed)
    }
}

/// The backend's handle on the windows and the tray.
pub struct EguiHost {
    pub bridge: Arc<Bridge>,
    pub tray: crate::tray::TrayCell,
    /// A preview (`--demo`): no system notifications.
    pub demo: bool,
}

impl Host for EguiHost {
    fn state(&self, snap: &Snapshot) {
        *lock(&self.bridge.snap) = Some(snap.clone());
        self.bridge.version.fetch_add(1, Ordering::Relaxed);
        if cfg!(windows) && !crate::shot::offscreen() {
            if let Some(theme) = self.bridge.theme() {
                crate::passive::sync_theme(theme);
                crate::waiting::sync_theme(theme);
                crate::mini::sync_theme(theme);
            }
            crate::waiting::sync_state();
            crate::mini::sync_state();
        }
        if self.bridge.main_visible.load(Ordering::Relaxed) {
            self.bridge.wake();
        } else {
            if (!cfg!(windows) || crate::shot::offscreen()) && self.bridge.mini_open.load(Ordering::Relaxed) {
                self.bridge.wake_of(crate::mini::id());
            }
            if self.bridge.overlay_needs_snap.load(Ordering::Relaxed) {
                self.bridge.wake_of(crate::overlay::id());
            }
        }
    }

    fn event(&self, ev: UiEvent) {
        lock(&self.bridge.events).push(ev);
        self.bridge.wake();
    }

    fn notify(&self, title: &str, body: &str) {
        if !self.demo {
            crate::notify::show(title, body);
        }
    }

    fn show_overlay(&self, card: &Value, passive: bool) {
        let serial = {
            let mut s = lock(&self.bridge.serial);
            *s += 1;
            *s
        };
        if cfg!(windows) && !crate::shot::offscreen() {
            if let Some(theme) = self.bridge.theme() {
                if passive {
                    crate::passive::sync_theme(theme);
                } else {
                    crate::waiting::sync_theme(theme);
                }
            }
            if passive {
                crate::passive::show(card.clone(), serial, self.bridge.clone());
            } else {
                crate::passive::hide();
                crate::waiting::show(card.clone(), serial, self.bridge.clone());
            }
            return;
        }
        *lock(&self.bridge.card) = Some(Card { card: card.clone(), passive, serial });
        self.bridge.wake();
    }

    fn hide_overlay(&self) {
        self.bridge.close_card();
        if cfg!(windows) && !crate::shot::offscreen() {
            crate::passive::hide();
            crate::waiting::hide();
        }
    }

    fn overlay_visible(&self) -> bool {
        self.bridge.overlay_visible.load(Ordering::Relaxed)
            || self.bridge.passive_visible.load(Ordering::Relaxed)
            || self.bridge.waiting_visible.load(Ordering::Relaxed)
    }

    fn main_visible(&self) -> bool {
        self.bridge.main_visible.load(Ordering::Relaxed)
    }

    fn show_main(&self) {
        self.bridge.ask_show_main();
    }

    fn tray(&self, prev: Option<&TrayView>, next: &TrayView) {
        crate::tray::apply(&self.tray, prev, next);
    }
}
