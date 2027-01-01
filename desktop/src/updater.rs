//! Self-update from GitHub Releases, no server of our own: the app reads `latest.json` of the
//! latest release (CI uploads it next to the signed packages), checks the package's minisign
//! signature against the public key below and installs it when no study day or lock is running.
//! Windows downloads the installer with the check and runs it silently with `/UPDATE` (the
//! installer starts the app again, in the tray). On Linux the check only finds the version: the
//! AppImage replaces its own file when it installs by itself, a .deb installs through pkexec when
//! the user presses "Restart and update".

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine;
use clockmanage_backend::{Shared, UpdateStatus};
use clockmanage_core::clock::{self, Ts};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use serde_json::Value;

const LATEST: &str = "https://github.com/NikGob/ClockManage/releases/latest/download/latest.json";
/// The minisign public key the release packages are signed with (base64 of the key file).
const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDBGRjM3NjIwMUUyOUNDOTcKUldTWHpDa2VJSGJ6RCtqWkUrZlcvMkhQNWs4L2tHTWdyT0Q0eHVLNXNwTlp4NVJHVlR3NzN5TWsK";
/// First check this long after the start (the app has settled, the network is up).
const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY_MS: Ts = 6 * 3600 * 1000;
/// An automatic install waits for this long without keyboard or mouse input.
const AWAY_MS: u64 = 5 * 60 * 1000;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const META_TIMEOUT: Duration = Duration::from_secs(25);

/// A newer release: its version, the package to download and its signature.
#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    signature: String,
}

#[derive(Default)]
pub struct Updates {
    status: Mutex<UpdateStatus>,
    /// The release found, with the verified package staged on disk in the app's private updates
    /// directory (Windows). Linux: staged only during `install` (an AppImage is ~80 MB).
    ready: Mutex<Option<(Release, Option<PathBuf>)>>,
    busy: Mutex<bool>,
    /// `by_itself()`, refreshed by the updater thread: on Linux it asks the desktop for the idle
    /// time, too slow for every snapshot.
    by_itself: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The backend's handle on the updater; the updater thread holds another.
#[derive(Clone, Default)]
pub struct EguiUpdater(pub Arc<Updates>);

impl clockmanage_backend::Updater for EguiUpdater {
    fn status(&self) -> UpdateStatus {
        let s = lock(&self.0.status).clone();
        UpdateStatus { state: if s.state.is_empty() { "idle" } else { s.state }, by_itself: self.0.by_itself.load(Ordering::Relaxed), ..s }
    }

    fn check(&self, shared: &Arc<Shared>, manual: bool) {
        check(&self.0, shared, manual);
    }

    fn install(&self, shared: &Arc<Shared>, auto: bool) -> Result<(), String> {
        install(&self.0, shared, auto)
    }
}

impl Updates {
    fn set(&self, shared: &Shared, f: impl FnOnce(&mut UpdateStatus)) {
        f(&mut lock(&self.status));
        shared.host.state(&shared.snapshot());
    }
}

/// Shared HTTP client from the backend (avoids spinning up a second TLS/connection pool).
pub fn http() -> &'static reqwest::blocking::Client {
    clockmanage_backend::meals::http_client()
}

/// Private staging folder inside ClockManage's own data directory (never world-writable `/tmp`).
fn updates_dir(shared: &Shared) -> Result<PathBuf, String> {
    let dir = shared.store.dir.join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Remove any leftover installer files from previous runs.
fn cleanup_stale(shared: &Shared) {
    let dir = shared.store.dir.join("updates");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn sanitize_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(80)
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        "ClockManage-update".to_owned()
    } else {
        clean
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

pub fn spawn(u: EguiUpdater, shared: Arc<Shared>) {
    let u = u.0;
    std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            cleanup_stale(&shared);
            refresh(&u, &shared);
            std::thread::sleep(FIRST_CHECK);
            let mut last_check: Ts = 0;
            // The check after which the install was last tried: a failed one waits for the next
            // check instead of every minute.
            let mut tried: Ts = 0;
            loop {
                refresh(&u, &shared);
                let now = clock::now_ts();
                if shared.lock().cfg.auto_update && now - last_check >= CHECK_EVERY_MS {
                    last_check = now;
                    check(&u, &shared, false);
                }
                // The update goes in by itself, but never under the user's hands and never
                // during a study day (a restart would pause the running timer).
                if installs_by_itself(&u, &shared) && tried < last_check && lock(&u.ready).is_some() && safe_to_restart(&shared) && user_away(&shared) {
                    tried = last_check;
                    let _ = install(&u, &shared, true);
                }
                std::thread::sleep(Duration::from_secs(60));
            }
        })
        .expect("spawn updater");
}

/// Look for a newer release and stage it on disk (Windows). `manual`: the user pressed "Check now".
fn check(u: &Updates, shared: &Arc<Shared>, manual: bool) {
    {
        let mut busy = lock(&u.busy);
        if *busy || lock(&u.ready).is_some() {
            return;
        }
        *busy = true;
    }
    u.set(shared, |s| {
        s.state = "checking";
        s.error = None;
    });
    let res = find().and_then(|found| match found {
        Some(r) if cfg!(windows) => {
            u.set(shared, |s| {
                s.state = "downloading";
                s.version = Some(r.version.clone());
            });
            download_to_disk(shared, &r).map(|path| Some((r, Some(path))))
        }
        other => Ok(other.map(|r| (r, None))),
    });
    let now = clock::now_ts();
    match res {
        Ok(Some((release, staged))) => {
            let version = release.version.clone();
            let state = if staged.is_some() { "ready" } else { "available" };
            *lock(&u.ready) = Some((release, staged));
            u.set(shared, |s| {
                s.state = state;
                s.version = Some(version.clone());
                s.checked_at = Some(now);
            });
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
            log::warn!("update check: {e}");
            u.set(shared, |s| {
                s.state = "error";
                s.error = Some(e);
                s.checked_at = Some(now);
            });
        }
    }
    *lock(&u.busy) = false;
}

/// The release in `latest.json`, if it is newer than this build and has a package for us.
fn find() -> Result<Option<Release>, String> {
    let res = http().get(LATEST).timeout(META_TIMEOUT).send().map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(res.status().to_string());
    }
    let json: Value = res.json().map_err(|e| e.to_string())?;
    pick(&json, env!("CARGO_PKG_VERSION"), &platform_keys())
}

/// The keys of `latest.json`'s `platforms` this build installs from, the most specific first.
fn platform_keys() -> Vec<String> {
    let arch = std::env::consts::ARCH;
    if cfg!(windows) {
        return vec![format!("windows-{arch}-nsis"), format!("windows-{arch}")];
    }
    #[cfg(target_os = "linux")]
    if clockmanage_backend::system::own_appimage().is_some() {
        return vec![format!("linux-{arch}-appimage"), format!("linux-{arch}")];
    }
    vec![format!("linux-{arch}-deb")]
}

fn pick(json: &Value, current: &str, keys: &[String]) -> Result<Option<Release>, String> {
    let version = json.get("version").and_then(Value::as_str).ok_or("latest.json: no version")?.trim_start_matches('v').to_owned();
    if !newer(&version, current) {
        return Ok(None);
    }
    let platforms = json.get("platforms").ok_or("latest.json: no platforms")?;
    let Some(p) = keys.iter().find_map(|k| platforms.get(k)) else {
        return Ok(None);
    };
    let field = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned).ok_or(format!("latest.json: no {k}"));
    Ok(Some(Release { version, url: field("url")?, signature: field("signature")? }))
}

/// `a` is a later version than `b` ("0.7.0" > "0.6.10"; a pre-release suffix is ignored).
fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.split(['-', '+']).next().unwrap_or_default().split('.').map(|x| x.parse().unwrap_or(0)).collect() };
    parse(a) > parse(b)
}

fn package_name(r: &Release) -> String {
    let raw_name = r.url.rsplit('/').next().unwrap_or("ClockManage-update");
    let safe_name = sanitize_filename(raw_name);
    let nonce = clockmanage_core::relay::new_link().down;
    format!("{}-{}-{safe_name}", sanitize_filename(&r.version), &nonce[..10])
}

/// Stream the package directly into the private `updates/` dir (unique, non-predictable filename)
/// and verify its minisign signature before returning the path. Deletes the file on any failure.
fn download_to_disk(shared: &Shared, r: &Release) -> Result<PathBuf, String> {
    let dir = updates_dir(shared)?;
    let mut res = http().get(&r.url).timeout(DOWNLOAD_TIMEOUT).send().map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(res.status().to_string());
    }
    let path = dir.join(package_name(r));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    if let Err(e) = std::io::copy(&mut res, &mut file).and_then(|_| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(e.to_string());
    }
    drop(file);
    if let Err(e) = verify_file(&path, &r.signature, PUBKEY) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

fn verify_file(path: &Path, signature: &str, pubkey: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    verify(&data, signature, pubkey)
}

/// minisign: both the key and the signature come base64-encoded, as the release tooling writes
/// them.
fn verify(data: &[u8], signature: &str, pubkey: &str) -> Result<(), String> {
    let b64 = |s: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|e| e.to_string())?;
        String::from_utf8(raw).map_err(|e| e.to_string())
    };
    let key = minisign_verify::PublicKey::decode(&b64(pubkey)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&b64(signature)?).map_err(|e| e.to_string())?;
    key.verify(data, &sig, true).map_err(|_| tr("updater_the_package_signature_doesnt_match").to_string())
}

/// Install and restart: the process ends here on success. `auto`: it installs by itself, nobody
/// pressed "Restart and update".
fn install(u: &Updates, shared: &Arc<Shared>, auto: bool) -> Result<(), String> {
    if !safe_to_restart(shared) {
        return Err(tr("updater_the_update_installs_after_the_study").into());
    }
    let Some((release, staged)) = lock(&u.ready).take() else {
        return Err(tr("updater_no_downloaded_update").into());
    };
    let path = match staged.filter(|p| p.exists()) {
        Some(p) => {
            // Re-verify right before executing so nothing modified the staged file while idle.
            if let Err(e) = verify_file(&p, &release.signature, PUBKEY) {
                let _ = std::fs::remove_file(&p);
                return Err(keep(u, shared, release, tr!("settings_update_failed", error = e)));
            }
            p
        }
        // Linux (or missing staged file): download and verify onto disk now.
        None => {
            *lock(&u.busy) = true;
            u.set(shared, |s| {
                s.state = "downloading";
                s.version = Some(release.version.clone());
            });
            let res = download_to_disk(shared, &release);
            *lock(&u.busy) = false;
            match res {
                // The download took a while: a day may have started or the user come back.
                Ok(p) if !safe_to_restart(shared) || (auto && !user_away(shared)) => {
                    let _ = std::fs::remove_file(&p);
                    return Err(keep(u, shared, release, tr("updater_the_update_installs_after_the_study").into()));
                }
                Ok(p) => p,
                Err(e) => return Err(keep(u, shared, release, tr!("settings_update_failed", error = e))),
            }
        }
    };
    match apply(&path) {
        Ok(()) => {
            // Lets go of the block list and the MCP port; the new version takes them over.
            let _ = shared.quit();
            crate::tray::exit(0)
        }
        Err(e) => {
            log::warn!("update install: {e}");
            let _ = std::fs::remove_file(&path);
            Err(keep(u, shared, release, tr!("settings_update_failed", error = e)))
        }
    }
}

/// Keep the release found when it didn't install, without holding a staged file: the next try
/// downloads it again.
fn keep(u: &Updates, shared: &Shared, release: Release, message: String) -> String {
    *lock(&u.ready) = Some((release, None));
    u.set(shared, |s| s.state = "available");
    message
}

/// Put the new version in place from the verified private file and start it in the tray.
fn apply(staged: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        // The installer closes this app, installs over it and starts it again in the tray
        // (`/UPDATE`); started from here it keeps our admin rights, so no UAC prompt.
        // Next startup cleans up `updates/`.
        std::process::Command::new(staged).args(["/S", "/UPDATE"]).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(own) = clockmanage_backend::system::own_appimage() {
            // Replace our own file, then start the new one in the tray.
            let next = own.with_extension("new");
            std::fs::copy(staged, &next).map_err(|e| e.to_string())?;
            std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            std::fs::rename(&next, &own).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(staged);
            std::process::Command::new(&own).arg("--background").spawn().map_err(|e| e.to_string())?;
            return Ok(());
        }
        // A .deb: pkexec asks for the password; the package's scripts restart the app.
        let ok = std::process::Command::new("pkexec").arg("dpkg").arg("-i").arg(staged).status().map_err(|e| e.to_string())?.success();
        let _ = std::fs::remove_file(staged);
        if !ok {
            return Err(tr("updater_the_package_didnt_install").into());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        std::process::Command::new(exe).arg("--background").spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn installs_by_itself(u: &Updates, shared: &Shared) -> bool {
    shared.lock().cfg.auto_update && u.by_itself.load(Ordering::Relaxed)
}

/// Windows installs by itself while nobody is at the PC, and so does the AppImage, which replaces
/// its own file, where the desktop tells how long nobody has touched the PC. A .deb asks for the
/// password (pkexec dpkg), so the user installs with "Restart and update".
fn by_itself() -> bool {
    #[cfg(target_os = "linux")]
    let appimage = clockmanage_backend::system::own_appimage().is_some();
    #[cfg(not(target_os = "linux"))]
    let appimage = false;
    cfg!(windows) || (appimage && clockmanage_backend::system::idle_ms().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.6.10", "0.6.3"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.6.3", "0.6.3"));
        assert!(!newer("0.6.3-beta", "0.6.3"));
    }

    #[test]
    fn the_most_specific_platform_wins() {
        let json = serde_json::json!({
            "version": "v9.0.0",
            "platforms": {
                "windows-x86_64": { "url": "https://x/old.exe", "signature": "a" },
                "windows-x86_64-nsis": { "url": "https://x/setup.exe", "signature": "b" },
            }
        });
        let keys = vec!["windows-x86_64-nsis".to_owned(), "windows-x86_64".to_owned()];
        let r = pick(&json, "0.6.3", &keys).unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str(), r.signature.as_str()), ("9.0.0", "https://x/setup.exe", "b"));
        assert_eq!(pick(&json, "9.0.0", &keys).unwrap(), None);
        assert_eq!(pick(&json, "0.6.3", &["linux-x86_64-deb".to_owned()]).unwrap(), None);
    }

    #[test]
    fn a_package_gets_another_name_each_time() {
        let r = Release { version: "9.0.0".into(), url: "https://x/setup.exe".into(), signature: String::new() };
        let (a, b) = (package_name(&r), package_name(&r));
        assert!(a != b && a.starts_with("9.0.0-cm") && a.ends_with("-setup.exe"), "{a} {b}");
    }

    #[test]
    fn a_package_without_the_right_signature_is_refused() {
        // The real key and a signature that isn't one: refused, never installed.
        assert!(verify(b"package", "dW50cnVzdGVk", PUBKEY).is_err());
    }
}
