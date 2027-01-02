//! The desktop app without its windows: the timer and its threads, blocking, the MCP server,
//! phone and iPhone sync, Meals, Sport. A window shell starts it with [`start`] and gets told what
//! to show through [`Host`]; it calls the functions in [`app`] (and [`meals`], [`sport`], [`coach`],
//! [`iphone`]) for what the user does.

pub mod address;
mod agent;
pub mod ai;
mod api_key;
pub mod app;
pub mod blocker;
pub mod coach;
#[cfg(target_os = "linux")]
pub mod idle;
mod inbox;
pub mod iphone;
pub mod mcp_server;
pub mod meals;
pub mod phone_server;
pub mod sound;
pub mod sport;
pub mod store;
pub mod system;
pub mod web;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clockmanage_core::clock;
use serde::Serialize;
use serde_json::Value;

pub use app::{Shared, Snapshot};

/// Something the windows should reload or show; the state itself comes through
/// [`Host::state`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// The config changed (settings, plan, templates, a paired phone): read it again.
    Config,
    /// The shopping list or a run of the agent changed.
    Meals,
    /// Today's workout, the visits, what came from the iPhone or the coach changed.
    Sport,
    /// The iPhone link changed.
    Iphone,
    /// The agent (MCP) or a phone changed something, not this window: say so.
    Agent { title: String, text: String },
}

/// The tray's changing part: its main action, the quit item and the tooltip, plus the two
/// static items that change only with the language.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrayView {
    pub action: String,
    pub enabled: bool,
    pub quit: String,
    pub quit_enabled: bool,
    pub tip: String,
    pub open: String,
    pub mini: String,
}

/// The window shell under the backend. Every method may be called from any thread and must
/// not wait for the UI thread.
pub trait Host: Send + Sync + 'static {
    /// A new state to show (the timer ticks, something changed).
    fn state(&self, snap: &Snapshot);
    fn event(&self, ev: UiEvent);
    /// A system notification.
    fn notify(&self, title: &str, body: &str);
    /// Show the full-screen card window with this card (`passive`: click-through, no focus).
    fn show_overlay(&self, card: &Value, passive: bool);
    fn hide_overlay(&self);
    fn overlay_visible(&self) -> bool;
    /// The main window is open and not minimized.
    fn main_visible(&self) -> bool;
    fn show_main(&self);
    /// The tray changed: `prev` is what it showed before (`None`: set everything).
    fn tray(&self, prev: Option<&TrayView>, next: &TrayView);
}

#[derive(Serialize, Clone, Default, Debug)]
pub struct UpdateStatus {
    /// idle | checking | available | downloading | ready | latest | error
    pub state: &'static str,
    /// The new version (available / downloading / ready).
    pub version: Option<String>,
    pub checked_at: Option<clock::Ts>,
    pub error: Option<String>,
    /// With automatic updates on, the update installs by itself (Windows; the AppImage on a
    /// desktop that tells how long nobody has touched the PC).
    pub by_itself: bool,
}

/// The self-update, which each shell does its own way.
pub trait Updater: Send + Sync + 'static {
    fn status(&self) -> UpdateStatus;
    /// Look for a newer release and download it; `manual`: the user pressed "Check now".
    fn check(&self, shared: &Arc<Shared>, manual: bool);
    /// Run the installer: the app exits and starts again. `auto`: nobody pressed the button.
    fn install(&self, shared: &Arc<Shared>, auto: bool) -> Result<(), String>;
}

/// Where the backend keeps its files and finds the bundled ones.
pub struct Paths {
    /// config.json, days/, blocker.json…
    pub data: PathBuf,
    /// The bundled Android APK and apk.json, served to paired phones.
    pub apk: Option<PathBuf>,
    /// A preview for development: the timer and the windows run on `data`, but nothing touches
    /// the system (no blocking, no autostart) and no server opens a port.
    pub demo: bool,
}

/// The app's data folder: `%APPDATA%\com.nikgob.clockmanage` on Windows,
/// `~/.local/share/com.nikgob.clockmanage` on Linux (where Tauri kept it too).
pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_default();
    base.join("com.nikgob.clockmanage")
}

/// Load the config and today, start the timer and every service, and return the shared state.
/// The shell builds its tray and windows after this.
pub fn start(paths: Paths, host: Box<dyn Host>, updater: Box<dyn Updater>) -> Arc<Shared> {
    let store = store::Store::new(paths.data.clone());
    // A first run fills the defaults (plan names, the phrase) in the system language.
    clockmanage_core::i18n::set(system::ui_lang());
    let (mut cfg, first_run) = store.load_config_or_new();
    let now = clock::now_ts();
    if first_run {
        cfg.tz = system::iana_tz();
        cfg.tz_offset_min = if cfg.tz.is_some() { cfg.tz_offset_at(now) } else { system::utc_offset_min() };
        cfg.ask_time_zone = true;
    } else if cfg.tz.is_some() {
        cfg.tz_offset_min = cfg.tz_offset_at(now);
    }
    system::apply_lang(&cfg);
    let before_lang = cfg.clone();
    cfg.follow_lang();
    if cfg.mcp_port == 0 {
        cfg.mcp_port = mcp_server::free_port(cfg.phone.port);
    }
    // Turned on in the file by hand.
    if cfg.sport.enabled && cfg.sport.topic.is_empty() {
        cfg.sport.new_link();
    }
    store.save_config(&cfg);
    let mut day = app::load_today(&store, &cfg, now);
    // Today's plan, still the untouched template, takes the defaults' new names too.
    if day.started_at.is_none() && day.plan == before_lang.profile(day.kind).plan {
        let plan = cfg.profile(day.kind).plan.clone();
        let _ = day.set_plan(now, plan, false);
    }
    store.save_day(&day);
    if cfg.drop_overrides_through(day.date) | cfg.apply_autolock_next(day.date) {
        store.save_config(&cfg);
    }
    let autostart = cfg.autostart;
    let (mcp_enabled, mcp_port) = (cfg.mcp_enabled, cfg.mcp_port);
    let phone_theme = store::read_json(&store.dir.join("phone-theme.json"));
    let blocker = blocker::Blocker::new(paths.data.join("blocker.json"));
    let (sport_rt, coach_rt) = (sport::SportRt::load(&store), coach::CoachRt::load(&store));

    let shared = Arc::new(Shared {
        inner: Mutex::new(app::Inner { cfg, day, force_emit: true, last_emit_sec: 0, last_access_sec: 0, last_save: now, last_kill_note: 0, resync: false }),
        store,
        blocker_status: Mutex::new(blocker.status()),
        blocker: Mutex::new(blocker),
        mcp: mcp_server::McpServer::default(),
        phone: phone_server::PhoneServer::default(),
        updates: updater,
        host,
        admin: system::is_admin(),
        overlay: Mutex::new(None),
        tray: Mutex::new(None),
        finish_token: Mutex::new(None),
        apk_dir: paths.apk,
        meals: Mutex::new(Default::default()),
        sport: Mutex::new(sport_rt),
        coach: Mutex::new(coach_rt),
        iphone: Mutex::new(Default::default()),
        phone_theme: Mutex::new(phone_theme),
        demo: paths.demo,
    });

    if shared.demo {
        app::spawn_ticker(shared.clone());
        return shared;
    }
    shared.mcp.start(shared.clone(), mcp_enabled, mcp_port);
    let cfg = shared.lock().cfg.clone();
    shared.phone.start(shared.clone(), &cfg);
    std::thread::spawn(move || {
        sound::warm_up();
        if let Err(e) = system::set_autostart(autostart) {
            eprintln!("{e}");
        }
    });
    app::spawn_ticker(shared.clone());
    meals::wake(&shared);
    sport::wake(&shared);
    coach::wake(&shared);
    iphone::wake(&shared);
    shared
}

/// `--cleanup` (run by the uninstaller): undo everything we put into the system — hosts
/// section, browser policies, launch-guard redirects, scheduled tasks.
pub fn cleanup() {
    let dir = data_dir();
    let mut b = blocker::Blocker::new(dir.join("blocker.json"));
    b.sync(None, true, false);
    b.sync_launch_guard(None, false);
    // Belt and braces: also every app from the saved block list.
    blocker::clear_guard_redirects(&store::Store::new(dir.clone()).load_config().blocklist.apps);
    let _ = std::fs::remove_file(dir.join("guard.beat"));
    let _ = system::set_autostart(false);
    system::remove_phone_firewall();
}
