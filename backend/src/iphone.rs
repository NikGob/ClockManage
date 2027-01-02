//! The paired iPhone web app (`pwa/`), whether Meals is on or off: pairing, Web Push out, and the
//! end-to-end sealed messages both ways (`clockmanage_core::relay`). Down through ntfy.sh go the
//! day (the timer, the plan and today's workout), the diet, the shopping list, the coach's words and
//! the races; up through `crate::inbox` come its push subscription, while Meals is on a new list asked for, marks and
//! diet edits, and while Sport is on the buttons of its page. Its thread starts once an iPhone is
//! linked.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use clockmanage_core::clock::{self, Ts};
use clockmanage_core::i18n::tr;
use clockmanage_core::iphone::Iphone;
use clockmanage_core::relay::{self, NTFY};
use clockmanage_core::tr;
use clockmanage_core::phone;
use clockmanage_core::webpush::{self, Subscription};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app::Shared;
use crate::inbox::Inbox;

const PAIR_MS: Ts = 10 * 60_000;
const VAPID_SUBJECT: &str = "https://github.com/NikGob/ClockManage";
/// ntfy.sh keeps a message 12 hours: the day is sent again before that even if it didn't change.
const DAY_REFRESH_MS: Ts = 10 * 3_600_000;
/// A change of the day waits this long, so a few quick presses go out as one message.
const DAY_SETTLE_MS: Ts = 3_000;
/// The longest wait before the line up is tried again.
const LINE_WAIT: Duration = Duration::from_secs(300);
/// The phone's clock and this PC's may be this far apart; further ahead, one was set wrong.
const CLOCK_GAP_MS: Ts = 60_000;

#[derive(Default)]
pub struct IphoneRt {
    pairing: Option<(String, Ts)>,
    error: Option<String>,
    /// Why the line up from the web app can't be opened.
    line_error: Option<String>,
    /// The day last sent: (version, Meals on, when), and a change seen but not sent yet.
    day_sent: Option<(String, bool, Ts)>,
    day_seen: Option<(String, Ts)>,
}

#[derive(Serialize)]
pub struct PairView {
    pub code: String,
    pub url: String,
    pub qr: String,
    pub until: Ts,
}

#[derive(Serialize)]
pub struct IphoneView {
    /// The web app is linked and takes notifications.
    pub paired: bool,
    /// A link exists (it may still be waiting for the web app's subscription).
    pub linked: bool,
    pub pairing: Option<PairView>,
    pub error: Option<String>,
}

fn rt(shared: &Shared) -> std::sync::MutexGuard<'_, IphoneRt> {
    shared.iphone.lock().unwrap_or_else(|e| e.into_inner())
}

fn emit(shared: &Shared) {
    shared.host.event(crate::UiEvent::Iphone);
}

fn save_cfg(shared: &Shared, f: impl FnOnce(&mut Iphone)) {
    {
        let mut g = shared.lock();
        f(&mut g.cfg.iphone);
        shared.store.save_config(&g.cfg);
    }
    shared.host.event(crate::UiEvent::Config);
}

fn link(shared: &Shared) -> Option<(relay::Link, Vec<u8>)> {
    let link = shared.lock().cfg.iphone.link.clone()?;
    let key = webpush::unb64(&link.key).ok()?;
    Some((link, key))
}

/// The iPhone thread, once an iPhone has been linked since the app started.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Call at start and after pairing: starts the thread the first time an iPhone is linked and
/// wakes it after a change. Without a linked iPhone there is no thread, or it sleeps.
pub fn wake(shared: &Arc<Shared>) {
    if let Some(t) = THREAD.get() {
        t.unpark();
    } else if shared.lock().cfg.iphone.link.is_some() {
        THREAD.get_or_init(|| start(shared.clone()));
    }
}

fn start(shared: Arc<Shared>) -> Thread {
    let handle = std::thread::Builder::new().name("iphone".into()).spawn(move || {
        let mut line = Line::default();
        let mut last_diet: Ts = 0;
        loop {
            if shared.lock().cfg.iphone.link.is_none() {
                rt(&shared).pairing = None;
                line = Line::default();
                std::thread::park();
                continue;
            }
            std::thread::park_timeout(Duration::from_secs(2));
            let now = clock::now_ts();
            let pairing = rt(&shared).pairing.is_some();
            listen(&shared, &mut line);
            if now - last_diet >= if pairing { 5_000 } else { 15_000 } {
                last_diet = now;
                crate::meals::publish(&shared, now);
                crate::coach::publish(&shared, now);
            }
            publish_day(&shared, now);
            let mut r = rt(&shared);
            if r.pairing.as_ref().is_some_and(|p| p.1 < now) {
                r.pairing = None;
                drop(r);
                emit(&shared);
            }
        }
    });
    handle.expect("iphone thread").thread().clone()
}

pub fn view(shared: &Shared) -> IphoneView {
    let (paired, linked, url_base) = {
        let g = shared.lock();
        let i = &g.cfg.iphone;
        (i.subscription.is_some(), i.link.is_some(), i.pwa_url.clone())
    };
    let r = rt(shared);
    IphoneView {
        paired,
        linked,
        error: r.error.clone().or_else(|| r.line_error.clone().filter(|_| linked)),
        pairing: r.pairing.as_ref().map(|(code, until)| {
            let url = format!("{url_base}?pair={}", code.replace('-', ""));
            PairView { code: code.clone(), qr: qr_svg(&url), url, until: *until }
        }),
    }
}

pub fn qr_svg(text: &str) -> String {
    use qrcode::render::svg;
    qrcode::QrCode::new(text.as_bytes())
        .map(|q| q.render::<svg::Color>().min_dimensions(220, 220).dark_color(svg::Color("#000000")).light_color(svg::Color("#ffffff")).build())
        .unwrap_or_default()
}

fn vapid_key(shared: &Shared) -> String {
    let key = shared.lock().cfg.iphone.vapid_key.clone();
    if !key.is_empty() {
        return key;
    }
    let key = webpush::new_key();
    let k = key.clone();
    save_cfg(shared, |i| i.vapid_key = k);
    key
}

/// Sends a push to the paired iPhone; `Ok(false)` when there is none. Apple keeps it for `ttl`
/// seconds while the iPhone is off.
pub fn push(shared: &Shared, payload: &str, ttl: u32) -> Result<bool, String> {
    let Some(sub) = shared.lock().cfg.iphone.subscription.clone() else { return Ok(false) };
    let key = vapid_key(shared);
    let body = webpush::encrypt(&sub, payload.as_bytes()).map_err(|e| tr!("meals_couldnt_send_to_the_iphone", error = e))?;
    let auth = webpush::vapid_auth(&key, &sub.endpoint, VAPID_SUBJECT, clock::now_ts() / 1000).map_err(|e| tr!("meals_couldnt_send_to_the_iphone", error = e))?;
    let res = crate::meals::http()
        .post(&sub.endpoint)
        .timeout(Duration::from_secs(25))
        .header("Authorization", auth)
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("TTL", ttl)
        .header("Urgency", "high")
        .body(body)
        .send()
        .map_err(|e| tr!("meals_couldnt_send_to_the_iphone", error = e.without_url()))?;
    match res.status().as_u16() {
        200..=299 => Ok(true),
        404 | 410 => {
            save_cfg(shared, |i| i.subscription = None);
            emit(shared);
            Err(tr("meals_the_iphone_turned_notifications_off").to_string())
        }
        code => Err(tr!("meals_couldnt_send_to_the_iphone", error = format!("HTTP {code} {}", res.text().unwrap_or_default().chars().take(120).collect::<String>()))),
    }
}

fn post_sealed(topic: &str, sealed: &str) -> Result<(), String> {
    for part in relay::parts(sealed) {
        let res = crate::meals::http().post(format!("{NTFY}/{topic}")).timeout(Duration::from_secs(25)).body(part).send().map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("ntfy: HTTP {}", res.status()));
        }
    }
    Ok(())
}

/// Seals a message for the web app and posts it down the link; `Ok(false)` when none is linked.
pub fn send(shared: &Shared, msg: &Value) -> Result<bool, String> {
    let Some((link, key)) = link(shared) else { return Ok(false) };
    post_sealed(&link.down, &relay::seal(&key, msg.to_string().as_bytes()))?;
    Ok(true)
}

/// A new pairing: a fresh link, posted under the code's topic for the web app to pick up.
pub fn pair(shared: &Arc<Shared>) -> Result<PairView, String> {
    let link = relay::new_link();
    let code = relay::pair_code();
    let vapid = webpush::public_key(&vapid_key(shared)).unwrap_or_default();
    let l = link.clone();
    save_cfg(shared, |i| {
        i.link = Some(l);
        i.subscription = None;
    });
    {
        let mut r = rt(shared);
        r.pairing = Some((code.clone(), clock::now_ts() + PAIR_MS));
        r.error = None;
        r.day_sent = None;
    }
    crate::meals::forget_published(shared);
    crate::coach::forget_published(shared);
    let msg = json!({ "up": link.up, "down": link.down, "key": link.key, "vapid": vapid, "pc": crate::system::pc_name() }).to_string();
    let sealed = relay::seal(&relay::pair_key(&code), msg.as_bytes());
    let topic = relay::pair_topic(&code);
    let s = shared.clone();
    std::thread::spawn(move || {
        if let Err(e) = post_sealed(&topic, &sealed) {
            rt(&s).error = Some(tr!("meals_couldnt_send_to_the_iphone", error = e));
            emit(&s);
        }
        wake(&s);
    });
    emit(shared);
    Ok(view(shared).pairing.expect("pairing just set"))
}

pub fn unpair(shared: &Shared) {
    save_cfg(shared, |i| {
        i.link = None;
        i.subscription = None;
    });
    rt(shared).pairing = None;
    emit(shared);
}

/// What the web app shows of the day: the timer's timeline and the plan, in the PC's language.
/// Nothing on the iPhone is blocked, so the lock and the block lists stay home. With it goes the
/// address the web app sends to, so a phone paired long ago learns a new one.
fn day_message(shared: &Shared, now: Ts) -> (String, bool, Value) {
    let (snap, meals, up) = {
        let g = shared.lock();
        (phone::snapshot(&g.day, &g.cfg, now), g.cfg.meals.enabled, g.cfg.iphone.link.as_ref().map(|l| l.up.clone()).unwrap_or_default())
    };
    let mut day = json!(snap);
    if let Some(o) = day.as_object_mut() {
        for k in ["lock", "can", "sites", "apps", "mode"] {
            o.remove(k);
        }
    }
    // The PC's colours, as the Android app gets them: the web app looks the same.
    let theme = shared.phone_theme.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let sport = json!(crate::sport::for_phone(shared, now));
    let version = format!("{} {up} {sport}", snap.version);
    let msg = json!({ "t": "day", "day": day, "meals": meals, "sport": sport, "pc": crate::system::pc_name(), "theme": theme, "up": up });
    (version, meals, msg)
}

/// Sends the day when it changed (and settled a moment), and every 10 hours.
fn publish_day(shared: &Shared, now: Ts) {
    let (version, meals, msg) = day_message(shared, now);
    let mut r = rt(shared);
    let fresh = r.day_sent.as_ref().is_some_and(|(v, m, at)| *v == version && *m == meals && now - at < DAY_REFRESH_MS);
    if fresh {
        r.day_seen = None;
        return;
    }
    // The first look at a change only notes it: the message goes once it held still (at once
    // when nothing was sent yet).
    let settled = match &r.day_seen {
        Some((v, at)) if *v == version => Some(now - at >= DAY_SETTLE_MS),
        _ => None,
    };
    match settled {
        Some(false) => return,
        None if r.day_sent.is_some() => {
            r.day_seen = Some((version, now));
            return;
        }
        _ => {}
    }
    drop(r);
    if send(shared, &msg).is_ok() {
        let mut r = rt(shared);
        r.day_sent = Some((version, meals, now));
        r.day_seen = None;
    }
}

/// The line up from the web app and what has come through it so far.
#[derive(Default)]
struct Line {
    /// The key of the link it is for.
    key: Vec<u8>,
    inbox: Option<Inbox>,
    came: Came,
    /// When it was last opened (or that failed), and how long after that to try again.
    tried: Option<Instant>,
    wait: Duration,
}

/// What has come from the phone. Kept on the disk: the service hands nothing over twice, and the
/// rest of a message, or an older one, may come after a restart.
#[derive(Default, Serialize, Deserialize)]
struct Came {
    /// The link it is for, by its way down.
    down: String,
    parts: relay::Parts,
    /// When the phone wrote the last message of each kind.
    written: HashMap<String, i64>,
}

impl Came {
    fn load(file: &Path, down: &str) -> Self {
        let kept: Option<Self> = crate::store::read_json(file);
        kept.filter(|came| came.down == down).unwrap_or_else(|| Self { down: down.into(), ..Self::default() })
    }

    fn save(&self, file: &Path) {
        let _ = crate::store::write_atomic(file, &json!(self).to_string());
    }

    /// Takes one body: the message, when that was its last missing part and it is a new one.
    fn take(&mut self, key: &[u8], body: &str, now: Ts) -> Option<Value> {
        let sealed = self.parts.add(body)?;
        let msg = serde_json::from_slice(&relay::open(key, &sealed).ok()?).ok()?;
        in_order(&mut self.written, &msg, now).then_some(msg)
    }
}

/// Applies what the web app sent since the last look; opens the line first when there is none.
fn listen(shared: &Arc<Shared>, line: &mut Line) {
    let Some((link, key)) = link(shared) else { return };
    let file = shared.store.dir.join("iphone-inbox.json");
    if line.key != key {
        // The app has just started, or it is another pairing, with an address of its own.
        *line = Line { key, came: Came::load(&file, &link.down), ..Line::default() };
    }
    if line.inbox.is_none() && line.tried.is_none_or(|t| t.elapsed() >= line.wait) {
        line.tried = Some(Instant::now());
        // Out of reach for minutes, not only for a moment: the phone gets another address.
        let other = link.up.is_empty() || line.wait == LINE_WAIT;
        line.wait = (line.wait * 2).clamp(Duration::from_secs(5), LINE_WAIT); // as Firefox does it
        let opened = Inbox::open(&link.up, &link.up_id, other);
        let error = opened.as_ref().err().map(|e| tr!("iphone_the_pc_cant_get_what_the", error = e));
        line.inbox = opened.ok();
        let mut r = rt(shared);
        if r.line_error != error {
            r.line_error = error;
            drop(r);
            emit(shared);
        }
    }
    let Some(inbox) = &mut line.inbox else { return };
    let taken = inbox.take(|body| {
        if let Some(msg) = line.came.take(&line.key, body, clock::now_ts()) {
            apply(shared, &msg);
        }
        line.came.save(&file); // before the service hears that it came
    });
    if (&inbox.address, &inbox.id) != (&link.up, &link.up_id) {
        save_cfg(shared, |i| {
            // Not into a link made in the meantime: that one gets an address of its own.
            if let Some(l) = i.link.as_mut().filter(|l| l.key == link.key) {
                (l.up, l.up_id) = (inbox.address.clone(), inbox.id.clone());
            }
        });
    }
    if let Err(e) = taken {
        eprintln!("iphone relay: {e}");
        line.inbox = None;
    } else if line.tried.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
        line.wait = Duration::ZERO; // it held: once it breaks, a new one at once
    }
}

/// One sent while the PC slept can come minutes after a newer one of its kind, and the web app sends
/// one again that may not have come: neither wins. A clock that was set wrong mustn't shut out what
/// is sent later.
fn in_order(written: &mut HashMap<String, i64>, msg: &Value, now: Ts) -> bool {
    let at = msg["at"].as_i64().unwrap_or(0);
    let mut newer = |kind: String| {
        let last = written.entry(kind).or_default();
        let newer = at > *last || *last > now + CLOCK_GAP_MS;
        if newer {
            *last = at;
        }
        newer
    };
    // Marks of two foods have nothing to do with each other.
    let in_order = newer(format!("{}{}", msg["t"], msg["name"]));
    // "I'm there" and "I'm done" of the Sport page count both, by when they were pressed.
    match msg["act"].as_str() {
        Some(act @ ("there" | "done")) => newer(format!("{}{act}", msg["t"])),
        _ => in_order,
    }
}

/// Applies one message: the web app's push subscription, a button of its Sport page; while Meals
/// is on, what steers the list and the diet.
fn apply(shared: &Arc<Shared>, msg: &Value) {
    if msg["t"] == "sub" {
        let Ok(sub) = serde_json::from_value::<Subscription>(msg["sub"].clone()) else { return };
        // The web app sends it again when the PC's address changes.
        if shared.lock().cfg.iphone.subscription.as_ref() == Some(&sub) {
            return;
        }
        save_cfg(shared, |i| i.subscription = Some(sub));
        rt(shared).pairing = None;
        emit(shared);
        let title = tr("meals_iphone_connected");
        let body = tr("iphone_it_shows_the_day_now_the");
        shared.notify(title, body);
        let hello = json!({ "title": title, "body": body, "tag": "day" }).to_string();
        if let Err(e) = push(shared, &hello, 7200) {
            rt(shared).error = Some(e);
            emit(shared);
        }
    } else if msg["t"] == "sport" {
        crate::sport::from_phone(shared, msg);
    } else if msg["t"] == "coach" {
        crate::coach::from_phone(shared, msg);
    } else {
        crate::meals::from_phone(shared, msg);
    }
}

// ---- what the windows ask for ----

pub fn iphone_state(s: &Arc<Shared>) -> IphoneView {
    view(s)
}

pub fn iphone_pair(s: &Arc<Shared>) -> Result<PairView, String> {
    pair(s)
}

pub fn iphone_unpair(s: &Arc<Shared>) {
    unpair(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_message_doesnt_win() {
        let mut written = HashMap::new();
        // In seconds.
        let mut comes = |t: &str, at: Ts, now: Ts| in_order(&mut written, &json!({ "t": t, "at": at * 1_000 }), now * 1_000);
        assert!(comes("diet", 504, 500), "by a clock a little ahead");
        assert!(!comes("diet", 504, 600), "the same one again");
        assert!(!comes("diet", 400, 600));
        assert!(comes("pick", 400, 600), "another kind");
        assert!(comes("diet", 9_000, 700), "from a phone's clock set wrong");
        assert!(comes("diet", 800, 800), "and set right again");
        assert!(comes("diet", 200, 200), "the PC's was wrong and is set right");
        assert!(!comes("diet", 100, 200));
        let mut mark = |name: &str, at: Ts| in_order(&mut written, &json!({ "t": "mark", "name": name, "at": at }), 1_000);
        assert!(mark("Fish", 600) && mark("Rice", 500), "of another food");
        assert!(!mark("Fish", 500));
        let mut press = |act: &str, at: Ts| in_order(&mut written, &json!({ "t": "sport", "act": act, "at": at }), 1_000);
        assert!(press("done", 800) && press("there", 300), "both happened");
        assert!(!press("there", 300) && !press("done", 800), "the same ones again");
        assert!(!press("skip", 700));
    }

    #[test]
    fn what_came_outlives_a_restart() {
        let dir = std::env::temp_dir().join(format!("cm-came-{}", std::process::id()));
        let file = dir.join("iphone-inbox.json");
        let (key, now) = (vec![7; 32], 1_000);
        let diet = |text: &str, at: Ts| relay::parts(&relay::seal(&key, json!({ "t": "diet", "text": text, "at": at }).to_string().as_bytes()));
        // The app starts anew for every body that comes.
        let comes = |body: &str| {
            let mut came = Came::load(&file, "cm1");
            let msg = came.take(&key, body, now);
            came.save(&file);
            msg.map(|msg| msg["text"].as_str().unwrap().to_string())
        };
        let text = "fish ".repeat(1_500);
        let parts = diet(&text, 500);
        let (last, first) = parts.split_last().unwrap();
        assert!(first.len() > 1 && first.iter().all(|body| comes(body).is_none()));
        assert_eq!(comes(last), Some(text));
        assert_eq!(comes(last), None, "the service saw no ack");
        assert_eq!(comes(&diet("older", 400)[0]), None);
        assert_eq!(comes(&diet("newer", 600)[0]).as_deref(), Some("newer"));
        assert!(Came::load(&file, "cm2").written.is_empty(), "another pairing");
        let _ = std::fs::remove_dir_all(dir);
    }
}
