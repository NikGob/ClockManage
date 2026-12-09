//! System notifications: the Windows notification centre, or the desktop's notification
//! daemon on Linux. Shown off the caller's thread: a slow daemon never holds the timer.

/// The id Windows files the notifications under (a Start-menu shortcut of an install carries it).
#[cfg(windows)]
const APP_ID: &str = "com.nikgob.clockmanage";

/// Unpackaged apps have no registered id of their own. This one is always registered, so a
/// toast still appears when ClockManage was started from a build folder.
#[cfg(windows)]
const POWERSHELL_APP_ID: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

pub fn show(title: &str, body: &str) {
    let (title, body) = (title.to_owned(), body.to_owned());
    std::thread::spawn(move || {
        crate::winshape::init_com();
        if toast(&title, &body, app_id()).is_err() {
            #[cfg(windows)]
            let _ = toast(&title, &body, Some(POWERSHELL_APP_ID));
        }
    });
}

fn app_id() -> Option<&'static str> {
    #[cfg(windows)]
    {
        Some(APP_ID)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `true` when the daemon accepted it.
fn toast(title: &str, body: &str, app_id: Option<&str>) -> Result<bool, ()> {
    let mut n = notify_rust::Notification::new();
    n.summary(title).body(body).appname("ClockManage");
    if let Some(id) = app_id {
        #[cfg(windows)]
        n.app_id(id);
        #[cfg(not(windows))]
        let _ = id;
    }
    match n.show() {
        Ok(_) => Ok(true),
        Err(e) => {
            log::warn!("notification: {e}");
            Err(())
        }
    }
}

