//! Self-update from GitHub Releases, no server of our own: the app reads `latest.json` of the
//! latest release (CI uploads it next to the signed installer), downloads the new installer in
//! the background and runs it when no study day or lock is running. On Linux the check only finds
//! the version: the AppImage downloads the package when it installs by itself, a .deb when the
//! user presses "Restart and update". The installer closes the app, installs over it and starts it
//! again: our NSIS hook does that (`installer-hooks.nsh`), because the plugin's own restart runs
//! it without admin rights and so asks for UAC.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockmanage_core::clock::{self, Ts};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_backend::{Shared, UpdateStatus};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

/// First check this long after the start (the app has settled, the network is up).
const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY_MS: Ts = 6 * 3600 * 1000;
/// An automatic install waits for this long without keyboard or mouse input.
const AWAY_MS: u64 = 5 * 60 * 1000;

pub struct Updates {
    app: AppHandle,
    pub status: Mutex<UpdateStatus>,
    /// The update found, with the installer downloaded and verified against the public key in
    /// tauri.conf.json. Linux: without it, until `install` (an AppImage is about 80 MB).
    ready: Mutex<Option<(Update, Option<Vec<u8>>)>>,
    busy: Mutex<bool>,
    /// `by_itself()`, refreshed by the updater thread: on Linux it asks the desktop for the idle
    /// time, too slow for every snapshot.
    by_itself: AtomicBool,
}

/// The backend's handle on the updater; the updater thread holds another.
#[derive(Clone)]
pub struct TauriUpdater(pub Arc<Updates>);

impl TauriUpdater {
    pub fn new(app: AppHandle) -> Self {
        Self(Arc::new(Updates {
            app,
            status: Mutex::default(),
            ready: Mutex::default(),
            busy: Mutex::default(),
            by_itself: AtomicBool::default(),
        }))
    }
}

impl clockmanage_backend::Updater for TauriUpdater {
    fn status(&self) -> UpdateStatus {
        self.0.status()
    }

    fn check(&self, shared: &Arc<Shared>, manual: bool) {
        check(&self.0, shared, manual)
    }

    fn install(&self, shared: &Arc<Shared>, auto: bool) -> Result<(), String> {
        install(&self.0, shared, auto)
    }
}

impl Updates {
    pub fn status(&self) -> UpdateStatus {
        let s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        UpdateStatus { state: if s.state.is_empty() { "idle" } else { s.state }, by_itself: self.by_itself.load(Ordering::Relaxed), ..s }
    }

    fn set(&self, shared: &Shared, f: impl FnOnce(&mut UpdateStatus)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
        shared.host.state(&shared.snapshot());
    }
}

/// Restarting now loses nothing: no day or single timer runs and nothing is blocked.
fn safe_to_restart(shared: &Shared) -> bool {
    let v = shared.snapshot().view;
    !v.lock.base && !v.lock.blocked && matches!(v.phase.kind.as_str(), "idle" | "done")
}

/// Nobody is in the middle of something: the window and the cards are closed, no end-of-block
/// line is waiting, no shopping list is being made (the user may pay for it), and the user has been
/// away from the keyboard for a while.
fn user_away(shared: &Shared) -> bool {
    !shared.host.main_visible()
        && !shared.host.overlay_visible()
        && shared.snapshot().view.pending_note.is_none()
        && clockmanage_backend::system::idle_ms().is_some_and(|ms| ms >= AWAY_MS)
        && !clockmanage_backend::meals::view(shared).running
}

fn refresh(u: &Updates, shared: &Shared) {
    let now = by_itself();
    if u.by_itself.swap(now, Ordering::Relaxed) != now {
        shared.host.state(&shared.snapshot());
    }
}

pub fn spawn(u: TauriUpdater, shared: Arc<Shared>) {
    let u = u.0;
    std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            refresh(&u, &shared);
            std::thread::sleep(FIRST_CHECK);
            let mut last_check: Ts = 0;
            // The check after which the install was last tried: a failed one (no network, a bad
            // package, a folder not writable) waits for the next check instead of every minute.
            let mut tried: Ts = 0;
            loop {
                refresh(&u, &shared);
                let now = clock::now_ts();
                let auto = shared.lock().cfg.auto_update;
                if auto && now - last_check >= CHECK_EVERY_MS {
                    last_check = now;
                    check(&u, &shared, false);
                }
                // Like Discord: the update goes in by itself, but never under the user's hands
                // and never during a study day (a restart would pause the running timer).
                if installs_by_itself(&u, &shared) && tried < last_check && u.ready.lock().unwrap_or_else(|e| e.into_inner()).is_some()
                    && safe_to_restart(&shared)
                    && user_away(&shared)
                {
                    tried = last_check;
                    let _ = install(&u, &shared, true);
                }
                std::thread::sleep(Duration::from_secs(60));
            }
        })
        .expect("spawn updater");
}

/// Look for a newer release and download it. `manual`: the user pressed "Check now".
fn check(u: &Updates, shared: &Arc<Shared>, manual: bool) {
    {
        let mut busy = u.busy.lock().unwrap_or_else(|e| e.into_inner());
        if *busy || u.ready.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return;
        }
        *busy = true;
    }
    u.set(shared, |s| {
        s.state = "checking";
        s.error = None;
    });
    let res = tauri::async_runtime::block_on(fetch(u, shared));
    let now = clock::now_ts();
    match res {
        Ok(Some((update, bytes))) => {
            let version = update.version.clone();
            let state = if bytes.is_some() { "ready" } else { "available" };
            *u.ready.lock().unwrap_or_else(|e| e.into_inner()) = Some((update, bytes));
            u.set(shared, |s| {
                s.state = state;
                s.version = Some(version.clone());
                s.checked_at = Some(now);
            });
            // The first answer on Wayland comes a moment after the start: ask again before choosing
            // the notice.
            refresh(u, shared);
            if !safe_to_restart(shared) || manual || !installs_by_itself(u, shared) {
                shared.notice(
                    &tr!("updater_clockmanage_is_ready", version = version),
                    if installs_by_itself(u, shared) { tr("updater_it_installs_by_itself_when_no") } else { tr("updater_press_restart_and_update_in_settings") },
                );
            }
        }
        Ok(None) => u.set(shared, |s| {
            s.state = "latest";
            s.version = None;
            s.checked_at = Some(now);
        }),
        Err(e) => {
            eprintln!("update check: {e}");
            u.set(shared, |s| {
                s.state = "error";
                s.error = Some(e);
                s.checked_at = Some(now);
            });
        }
    }
    *u.busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
}

async fn fetch(u: &Updates, shared: &Arc<Shared>) -> Result<Option<(Update, Option<Vec<u8>>)>, String> {
    // The installer starts after a hard exit: remove the tray icon first, or a ghost stays.
    let app = u.app.clone();
    let updater = u
        .app
        .updater_builder()
        .on_before_exit(move || app.cleanup_before_exit())
        .restart_after_install(false)
        .build()
        .map_err(|e| e.to_string())?;
    find(&updater, |version| downloading(u, shared, version)).await
}

/// Windows downloads the installer with the check. Linux notes the version and downloads the
/// package when it installs, so it doesn't hold it in memory until then.
async fn find(updater: &Updater, on_download: impl FnOnce(&str)) -> Result<Option<(Update, Option<Vec<u8>>)>, String> {
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    if !cfg!(windows) {
        return Ok(Some((update, None)));
    }
    on_download(&update.version);
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    Ok(Some((update, Some(bytes))))
}

fn downloading(u: &Updates, shared: &Shared, version: &str) {
    u.set(shared, |s| {
        s.state = "downloading";
        s.version = Some(version.to_owned());
    });
}

/// Run the installer: the app exits here and the installer starts it again. `auto`: it installs by
/// itself, nobody pressed "Restart and update".
fn install(u: &Updates, shared: &Arc<Shared>, auto: bool) -> Result<(), String> {
    if !safe_to_restart(shared) {
        return Err(tr("updater_the_update_installs_after_the_study").into());
    }
    let ready = u.ready.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some((update, bytes)) = ready else {
        return Err(tr("updater_no_downloaded_update").into());
    };
    let bytes = match bytes {
        Some(bytes) => bytes,
        // Linux: the check found the version only, so the package downloads now. `busy` keeps
        // the 6-hourly check out meanwhile.
        None => {
            *u.busy.lock().unwrap_or_else(|e| e.into_inner()) = true;
            downloading(u, shared, &update.version);
            let res = tauri::async_runtime::block_on(update.download(|_, _| {}, || {}));
            *u.busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
            match res {
                // The download took a while: a day may have started or the user come back.
                Ok(_) if !safe_to_restart(shared) || (auto && !user_away(shared)) => {
                    return Err(keep(u, shared, update, tr("updater_the_update_installs_after_the_study").into()));
                }
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("update download: {e}");
                    return Err(keep(u, shared, update, tr!("settings_update_failed", error = e)));
                }
            }
        }
    };
    // Windows: exits the process on success. Linux: the new AppImage or package is in place.
    match update.install(&bytes) {
        Ok(()) if auto => restart_in_tray(u),
        Ok(()) => u.app.restart(),
        Err(e) => {
            eprintln!("update install: {e}");
            // Windows: the tray icon is gone and the windows are hidden by now (on_before_exit):
            // start over clean; the next check downloads the update again.
            if cfg!(windows) {
                u.app.restart();
            }
            // Linux (the password prompt cancelled, a folder not writable): keep the update.
            Err(keep(u, shared, update, tr!("settings_update_failed", error = e)))
        }
    }
}

/// Linux: keep the update found when it didn't install, but not its bytes: the next try downloads
/// it again.
fn keep(u: &Updates, shared: &Shared, update: Update, message: String) -> String {
    *u.ready.lock().unwrap_or_else(|e| e.into_inner()) = Some((update, None));
    u.set(shared, |s| s.state = "available");
    message
}

/// Start the new AppImage in the tray, as the Windows installer does (`installer-hooks.nsh`):
/// `restart` keeps this run's arguments, so it would open the window if the user started the app.
fn restart_in_tray(u: &Updates) -> ! {
    let mut env = u.app.env();
    if !env.args_os.iter().any(|a| a == "--background") {
        env.args_os.push("--background".into());
    }
    u.app.cleanup_before_exit();
    tauri::process::restart(&env)
}

fn installs_by_itself(u: &Updates, shared: &Shared) -> bool {
    shared.lock().cfg.auto_update && u.by_itself.load(Ordering::Relaxed)
}

/// Windows installs by itself while nobody is at the PC, and so does the AppImage, which replaces
/// its own file, where the desktop tells how long nobody has touched the PC. A .deb asks for the
/// password (pkexec dpkg), so the user installs with "Restart and update"; so does the AppImage
/// on a desktop that doesn't tell (a Wayland compositor without ext-idle-notify).
fn by_itself() -> bool {
    by_itself_if(|| clockmanage_backend::system::idle_ms().is_some())
}

fn by_itself_if(idle_known: impl FnOnce() -> bool) -> bool {
    #[cfg(target_os = "linux")]
    let appimage = clockmanage_backend::system::own_appimage().is_some();
    #[cfg(not(target_os = "linux"))]
    let appimage = false;
    cfg!(windows) || (appimage && idle_known())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Only Windows downloads the package with the check: on Linux it would sit in memory (an
    /// AppImage is about 80 MB) until the user presses "Restart and update".
    #[test]
    fn only_windows_downloads_with_the_check() {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let base = format!("http://{}", server.server_addr());
        let downloads = Arc::new(AtomicUsize::new(0));
        let (srv, count, url) = (server.clone(), downloads.clone(), base.clone());
        std::thread::spawn(move || {
            for req in srv.incoming_requests() {
                let body = if req.url() == "/latest.json" {
                    let package = serde_json::json!({ "url": format!("{url}/package"), "signature": "unsigned" });
                    let platforms: serde_json::Map<_, _> =
                        ["linux", "windows"].iter().map(|os| (format!("{os}-{}", std::env::consts::ARCH), package.clone())).collect();
                    serde_json::json!({ "version": "99.0.0", "platforms": platforms }).to_string()
                } else {
                    count.fetch_add(1, Ordering::SeqCst);
                    "package".into()
                };
                let _ = req.respond(tiny_http::Response::from_string(body));
            }
        });
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            serde_json::json!({ "pubkey": "unused", "endpoints": [format!("{base}/latest.json")], "dangerousInsecureTransportProtocol": true }),
        );
        let app = tauri::test::mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(context).unwrap();
        let updater = app.updater_builder().build().unwrap();

        let mut announced = None;
        let found = tauri::async_runtime::block_on(find(&updater, |version| announced = Some(version.to_owned())));
        if cfg!(windows) {
            assert_eq!(downloads.load(Ordering::SeqCst), 1);
            assert_eq!(announced.as_deref(), Some("99.0.0"));
            assert!(found.is_err(), "an unsigned package passed");
        } else {
            let (update, bytes) = found.unwrap().expect("no update found");
            assert_eq!(update.version, "99.0.0");
            assert!(bytes.is_none() && announced.is_none());
            assert_eq!(downloads.load(Ordering::SeqCst), 0, "the check downloaded the package");
            // "Restart and update" downloads it (and refuses it: it isn't signed).
            assert!(tauri::async_runtime::block_on(update.download(|_, _| {}, || {})).is_err());
            assert_eq!(downloads.load(Ordering::SeqCst), 1);
        }
    }

    /// Windows and the AppImage install by themselves; a .deb waits for "Restart and update",
    /// because pkexec asks for the password, and so does the AppImage where the desktop doesn't
    /// tell the idle time.
    #[test]
    fn a_deb_never_installs_by_itself() {
        if cfg!(windows) {
            assert!(by_itself_if(|| false));
            return;
        }
        assert!(!by_itself_if(|| true), "a .deb installs by itself");
        let mount = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        std::env::set_var("APPIMAGE", "/home/you/ClockManage.AppImage");
        std::env::set_var("APPDIR", &mount);
        assert!(by_itself_if(|| true), "the AppImage waits for Restart and update");
        assert!(!by_itself_if(|| false), "the AppImage installs by itself with the idle time unknown");
        // The .deb app started from an AppImage app's terminal inherits both variables.
        std::env::set_var("APPDIR", "/tmp/.mount_other");
        assert!(!by_itself_if(|| true), "a .deb started from an AppImage installs by itself");
        std::env::remove_var("APPIMAGE");
        std::env::remove_var("APPDIR");
    }
}
