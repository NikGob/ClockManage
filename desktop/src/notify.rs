//! System notifications: the Windows notification centre, or the desktop's notification
//! daemon on Linux. Shown off the caller's thread: a slow daemon never holds the timer.

/// The id Windows files the notifications under (the installer's shortcut carries it).
#[cfg(windows)]
const APP_ID: &str = "com.nikgob.clockmanage";

pub fn show(title: &str, body: &str) {
    let (title, body) = (title.to_owned(), body.to_owned());
    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&title).body(&body).appname("ClockManage");
        #[cfg(windows)]
        n.app_id(APP_ID);
        if let Err(e) = n.show() {
            log::warn!("notification: {e}");
        }
    });
}
