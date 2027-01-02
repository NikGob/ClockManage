//! Sport, an optional feature: what the iPhone's automations send through ntfy.sh, the reminders
//! to go and the journal of visits (`sport.json`). The rules are in `clockmanage_core::sport`.
//! While Sport is off its thread doesn't even start, or sleeps.

use std::sync::{Arc, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use clockmanage_core::chrono::NaiveDate;
use clockmanage_core::clock::{self, Ts, TzSpec, MIN, SEC};
use clockmanage_core::i18n::tr;
use clockmanage_core::sport::{self, By, Journal, Line, Meant, Overview, Sport, State};
use clockmanage_core::tr;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app::{fmt_dur, Shared};
use crate::sound::Sound;
use crate::store;

/// How often the PC looks for the iPhone's lines: while the link is on the screen, around a
/// workout, and otherwise. ntfy.sh lets one address ask once in 5 seconds all day long, and the
/// iPhone at home shares it with the PC.
const LOOK_SETUP: i64 = 10 * SEC;
const LOOK_SOON: i64 = 20 * SEC;
const LOOK: i64 = 2 * MIN;
/// After errors it looks less and less often, down to this: ntfy.sh shuts out for hours whoever
/// keeps asking.
const LOOK_MAX: i64 = 10 * MIN;
/// After a start or a sleep a reminder waits this long: the iPhone may have been at the gym for an
/// hour, or the day was skipped in the web app, and that gets here first.
const GRACE: i64 = MIN;
/// What happened longer ago is no news for the iPhone.
const NEWS: i64 = 15 * MIN;

pub struct SportRt {
    journal: Journal,
    /// The last look that worked; what is wrong, for the settings, and how many failed in a row.
    looked: Option<Ts>,
    error: Option<String>,
    fails: u32,
    /// The link is on the screen, until then at least.
    setup: Ts,
    /// The reminder's card comes once the one about the study day is answered.
    owed: bool,
}

impl SportRt {
    pub fn load(store: &store::Store) -> Self {
        Self { journal: store.load_sport(), looked: None, error: None, fails: 0, setup: 0, owed: false }
    }

    fn look_every(&self, cfg: &Sport, tz: TzSpec, now: Ts) -> i64 {
        let every = match self.journal.state(cfg, tz, now) {
            _ if now < self.setup => LOOK_SETUP,
            State::Soon | State::Window | State::Going | State::Late | State::Gym => LOOK_SOON,
            _ => LOOK,
        };
        (every << self.fails.min(6)).min(LOOK_MAX)
    }
}

/// What the Sport screen shows.
#[derive(Clone, Serialize)]
pub struct SportView {
    pub now: Overview,
    pub journal: Journal,
    pub looked: Option<Ts>,
    pub error: Option<String>,
}

fn rt(shared: &Shared) -> std::sync::MutexGuard<'_, SportRt> {
    shared.sport.lock().unwrap_or_else(|e| e.into_inner())
}

/// The settings and the time zone. Never asked for while `rt` is held: the timer's thread takes
/// them the other way round.
fn settings(shared: &Shared) -> (Sport, TzSpec) {
    let g = shared.lock();
    (g.cfg.sport.clone(), g.cfg.tz_spec())
}

fn emit(shared: &Shared) {
    shared.host.event(crate::UiEvent::Sport);
}

/// The sport thread, once Sport has been on since the app started.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Starts the thread the first time Sport is on, and wakes it after a change. While Sport is off
/// there is no thread, or it sleeps.
pub fn wake(shared: &Arc<Shared>) {
    if let Some(t) = THREAD.get() {
        t.unpark();
    } else if enabled(shared) {
        THREAD.get_or_init(|| start(shared.clone()));
    }
}

/// Turned on or off in the settings, or its days or times changed. The user may still be setting
/// them: no reminder rings at once.
pub fn switched(shared: &Arc<Shared>) {
    {
        let mut r = rt(shared);
        (r.journal.reminded, r.owed) = (Some(clock::now_ts()), false);
    }
    wake(shared);
}

fn enabled(shared: &Shared) -> bool {
    shared.lock().cfg.sport.enabled
}

fn start(shared: Arc<Shared>) -> Thread {
    let handle = std::thread::Builder::new().name("sport".into()).spawn(move || {
        // When this run began, when the thread last ran and last looked, and the state it showed.
        let (mut since, mut ran, mut tried) = (clock::now_ts(), clock::now_ts(), 0);
        let mut shown = None;
        loop {
            if !enabled(&shared) {
                std::thread::park();
                ran = 0;
                continue;
            }
            let now = clock::now_ts();
            if !(0..MIN).contains(&(now - ran)) {
                // Turned on just now, or the PC slept (or its clock was set).
                (since, tried) = (now, 0);
                rt(&shared).fails = 0;
            }
            let (cfg, tz) = settings(&shared);
            let is_due = |j: &Journal, now: Ts| now - since >= GRACE && is_due(j, &cfg, tz, now);
            let (every, mut due, failing) = {
                let r = rt(&shared);
                (r.look_every(&cfg, tz, now), is_due(&r.journal, now), r.fails > 0)
            };
            // Right before a reminder too: it doesn't ring for somebody who is there already.
            if now - tried >= every || (due && !failing && now - tried >= 5 * SEC) {
                look(&shared, &cfg);
                tried = clock::now_ts();
            }
            let now = clock::now_ts();
            let state = {
                let mut r = rt(&shared);
                if r.journal.settle(&cfg, now) {
                    shared.store.save_sport(&r.journal);
                    shown = None;
                }
                due = is_due(&r.journal, now);
                (clock::local_date(now, tz), r.journal.state(&cfg, tz, now))
            };
            if due {
                remind(&shared, &cfg, tz, now);
            } else {
                card_again(&shared, &cfg, tz, now);
            }
            if shown != Some(state) {
                shown = Some(state);
                close_card(&shared, &cfg, tz, now);
                emit(&shared);
            }
            ran = clock::now_ts();
            std::thread::park_timeout(Duration::from_secs(1));
        }
    });
    handle.expect("sport thread").thread().clone()
}

fn is_due(journal: &Journal, cfg: &Sport, tz: TzSpec, now: Ts) -> bool {
    journal.next_reminder(cfg, tz, now).is_some_and(|at| at <= now)
}

/// Asks ntfy.sh for the iPhone's lines and takes the new ones.
fn look(shared: &Arc<Shared>, cfg: &Sport) {
    let ask = || crate::meals::http().get(cfg.poll_url()).timeout(Duration::from_secs(10)).send()?.error_for_status()?.text();
    // The address is the secret: it doesn't go into a message.
    let got = ask().map(|body| sport::lines(&body)).map_err(|e| tr!("sport_ntfy_doesnt_answer", error = e.without_url()));
    let now = clock::now_ts();
    let error = match &got {
        Ok(lines) => lines.iter().any(|l| l.ahead(now)).then(|| tr("sport_this_pcs_clock_is_slow").to_owned()),
        Err(e) => Some(e.clone()),
    };
    let changed = {
        let mut r = rt(shared);
        let had = std::mem::replace(&mut r.error, error);
        if got.is_ok() {
            (r.looked, r.fails) = (Some(now), 0);
        } else {
            r.fails += 1;
        }
        had != r.error
    };
    if changed {
        emit(shared);
    }
    if let Ok(lines) = got {
        take(shared, &lines, now);
    }
}

/// Takes the lines not seen before, and tells the iPhone what came of the last one: that is how
/// its owner knows the signal got through.
fn take(shared: &Arc<Shared>, lines: &[Line], now: Ts) {
    let (cfg, tz) = settings(shared);
    let (news, visit) = {
        let mut r = rt(shared);
        let news: Vec<(Meant, Ts)> = lines.iter().filter_map(|l| Some((r.journal.signal(&cfg, tz, l, now)?, l.at))).collect();
        if news.is_empty() {
            return;
        }
        shared.store.save_sport(&r.journal);
        (news, r.journal.visits.last().cloned())
    };
    close_card(shared, &cfg, tz, now);
    emit(shared);
    let last = news.iter().rev().find(|(m, _)| matches!(m, Meant::Arrived | Meant::Left | Meant::Passed));
    let (Some((meant, _)), Some(v)) = (last.filter(|(m, at)| *m != Meant::Passed && now - at < NEWS), visit) else { return };
    let (title, text) = if *meant == Meant::Arrived {
        (tr!("sport_place_since", place = cfg.place, time = clock::hm(v.from, tz)), tr("sport_the_iphone_said_you_arrived"))
    } else {
        (tr!("sport_workout_done", time = fmt_dur(v.len(now))), tr("sport_how_hard_was_it"))
    };
    shared.push_iphone(&title, text, "sport");
}

fn remind(shared: &Arc<Shared>, cfg: &Sport, tz: TzSpec, now: Ts) {
    let today = {
        let mut r = rt(shared);
        r.journal.reminded = Some(now);
        shared.store.save_sport(&r.journal);
        r.journal.overview(cfg, tz, now)
    };
    let (title, text) = sport::reminder(cfg, today.starts, today.until, now);
    if cfg.pc_alarm {
        shared.play(Sound::Alarm);
        show_card(shared, cfg, &today, now);
    } else {
        shared.play(Sound::Ping);
    }
    shared.notify(&title, &text);
    shared.push_iphone(&title, &text, "sport");
}

/// A card that waits for an answer about the study day stays, and this one comes after it.
fn show_card(shared: &Shared, cfg: &Sport, today: &Overview, now: Ts) {
    let busy = shared.waiting_card().is_some_and(|kind| kind != "gym");
    rt(shared).owed = busy;
    if !busy {
        let (title, text) = sport::reminder(cfg, today.starts, today.until, now);
        // The last one has no next.
        let again = (cfg.repeat && now + i64::from(cfg.repeat_min) * MIN < today.ends).then_some(cfg.repeat_min);
        shared.show_overlay(json!({ "kind": "gym", "passive": false, "title": title, "text": text, "repeat_min": again }));
    }
}

/// A card about the study day took the place of the reminder's.
pub fn covered(shared: &Shared) {
    rt(shared).owed = true;
}

fn card_again(shared: &Shared, cfg: &Sport, tz: TzSpec, now: Ts) {
    if !rt(shared).owed {
        return;
    }
    let today = rt(shared).journal.overview(cfg, tz, now);
    if !calling(today.state) {
        rt(shared).owed = false;
    } else if shared.waiting_card().is_none() {
        show_card(shared, cfg, &today, now);
    }
}

fn calling(state: State) -> bool {
    matches!(state, State::Soon | State::Window | State::Late)
}

/// Closes a reminder's card once there is nothing to remind of.
fn close_card(shared: &Shared, cfg: &Sport, tz: TzSpec, now: Ts) {
    let state = rt(shared).journal.state(cfg, tz, now);
    if !calling(state) && shared.waiting_card().as_deref() == Some("gym") {
        shared.host.hide_overlay();
    }
}

/// Changes the journal, keeps it and shows it.
fn change<T>(shared: &Shared, f: impl FnOnce(&mut Journal, &Sport, TzSpec, Ts) -> T) -> T {
    let ((cfg, tz), now) = (settings(shared), clock::now_ts());
    let out = {
        let mut r = rt(shared);
        let out = f(&mut r.journal, &cfg, tz, now);
        shared.store.save_sport(&r.journal);
        out
    };
    close_card(shared, &cfg, tz, now);
    emit(shared);
    out
}

/// What a button says, here or in the web app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    Going,
    There,
    Done,
    /// The visit that goes on isn't one (`Journal::not_there`).
    NotThere,
    Skip,
    /// The next reminder comes `repeat_min` after this.
    Later,
    /// Takes back a skip or "I'm going".
    Undo,
}

/// `at`: when it was pressed. The web app's press may get here hours later.
fn act(shared: &Shared, act: Act, at: Ts) {
    change(shared, |j, cfg, tz, now| {
        let date = clock::local_date(at, tz);
        match act {
            Act::Going => j.going = sport::later(j.going, at, now),
            Act::There => _ = j.arrive(cfg, at, By::Hand),
            Act::Done => _ = j.leave(cfg, tz, at, By::Hand),
            Act::NotThere => j.not_there(at),
            Act::Skip => _ = j.skips.insert(date, String::new()),
            Act::Later => j.reminded = sport::later(j.reminded, at, now),
            Act::Undo => j.going = None,
        }
        if !matches!(act, Act::Skip | Act::NotThere) {
            j.skips.remove(&date);
        }
    });
}

/// What the web app's Sport page sent. Ignored while Sport is off.
pub fn from_phone(shared: &Arc<Shared>, msg: &Value) {
    let ((cfg, _), now) = (settings(shared), clock::now_ts());
    if !cfg.enabled {
        return;
    }
    let at = msg["at"].as_i64().unwrap_or(0).min(now);
    if let Ok(a) = serde_json::from_value(msg["act"].clone()) {
        // The PC was off when it was pressed: first what the iPhone said before that.
        if now - at > MIN && !shared.demo {
            look(shared, &cfg);
        }
        act(shared, a, at);
    } else if let (Some(from), Some(effort)) = (msg["from"].as_i64(), msg["effort"].as_u64()) {
        let _ = sport_rate(shared, from, effort.min(10) as u8);
    }
}

/// Every workout on record.
pub(crate) fn journal(shared: &Shared) -> Journal {
    rt(shared).journal.clone()
}

/// Today's workout for the web app; `None` while Sport is off.
pub fn for_phone(shared: &Shared, now: Ts) -> Option<Value> {
    let (cfg, tz) = settings(shared);
    if !cfg.enabled {
        return None;
    }
    let today = rt(shared).journal.overview(&cfg, tz, now);
    Some(json!({
        "now": today, "place": cfg.place, "goal": cfg.goal, "lead_min": cfg.lead_min,
        "repeat_min": cfg.repeat.then_some(cfg.repeat_min), "link": cfg.link(), "coach": cfg.coach.enabled,
    }))
}

// ---- what the windows ask for ----

pub fn sport_state(s: &Shared) -> SportView {
    let ((cfg, tz), now) = (settings(s), clock::now_ts());
    let r = rt(s);
    SportView { now: r.journal.overview(&cfg, tz, now), journal: r.journal.clone(), looked: r.looked, error: r.error.clone() }
}

pub fn sport_act(s: &Shared, a: Act) {
    act(s, a, clock::now_ts());
}

/// A workout typed in: it ended just now, or on `day` it was at the usual time.
pub fn sport_log(s: &Shared, name: &str, minutes: i64, day: Option<NaiveDate>) -> Result<(), String> {
    change(s, |j, cfg, tz, now| {
        let end = day.map_or(now, |d| now.min(clock::date_minute(d, tz, cfg.time_min) + minutes * MIN));
        j.log(name, minutes, end)
    })
}

/// How hard the workout that began at `from` was.
pub fn sport_rate(s: &Shared, from: Ts, effort: u8) -> Result<(), String> {
    change(s, |j, _, _, _| j.rate(from, effort))
}

/// The workout that began at `from` began at `start` and ended at `end`.
pub fn sport_correct(s: &Shared, from: Ts, start: Ts, end: Ts) -> Result<(), String> {
    change(s, |j, _, _, now| j.correct(from, start, end, now))
}

pub fn sport_remove(s: &Shared, from: Ts) {
    change(s, |j, _, _, _| j.remove(from));
}

/// The link is on the screen: somebody sets the iPhone up and waits for its first line.
pub fn sport_setup(s: &Shared) {
    rt(s).setup = clock::now_ts() + 30 * SEC;
}

/// Opens the guide: how to set the iPhone up, step by step.
pub fn sport_guide() -> Result<(), String> {
    crate::system::open_page("https://github.com/NikGob/ClockManage/blob/main/docs/sport.md")
}

/// A new link; the old one goes nowhere from now on.
pub fn sport_new_link(s: &Shared) {
    {
        let mut g = s.lock();
        g.cfg.sport.new_link();
        s.store.save_config(&g.cfg);
    }
    s.host.event(crate::UiEvent::Config);
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{Host, Paths, Snapshot, TrayView, UiEvent, UpdateStatus, Updater};

    /// What the app showed: the card on the screen and the notices.
    #[derive(Default)]
    pub struct Seen {
        card: Option<Value>,
        pub notices: Vec<String>,
    }

    struct FakeHost(Arc<Mutex<Seen>>);

    impl Host for FakeHost {
        fn state(&self, _: &Snapshot) {}
        fn event(&self, _: UiEvent) {}
        fn notify(&self, title: &str, _: &str) {
            self.0.lock().unwrap().notices.push(title.into());
        }
        fn show_overlay(&self, card: &Value, _: bool) {
            self.0.lock().unwrap().card = Some(card.clone());
        }
        fn hide_overlay(&self) {
            self.0.lock().unwrap().card = None;
        }
        fn overlay_visible(&self) -> bool {
            self.0.lock().unwrap().card.is_some()
        }
        fn main_visible(&self) -> bool {
            true
        }
        fn show_main(&self) {}
        fn tray(&self, _: Option<&TrayView>, _: &TrayView) {}
    }

    struct NoUpdates;

    impl Updater for NoUpdates {
        fn status(&self) -> UpdateStatus {
            UpdateStatus::default()
        }
        fn check(&self, _: &Arc<Shared>, _: bool) {}
        fn install(&self, _: &Arc<Shared>, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    /// The app without its threads, in a folder of its own, with a workout that began 10 minutes ago.
    pub fn app(name: &str) -> (Arc<Shared>, Arc<Mutex<Seen>>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("cm-sport-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shared = crate::start(Paths { data: dir.clone(), apk: None, demo: true }, Box::new(FakeHost(seen.clone())), Box::new(NoUpdates));
        let mut cfg = shared.lock().cfg.clone();
        // A zone in which it is noon now: no test crosses midnight.
        let utc = clock::minute_of_day(clock::now_ts(), TzSpec::Fixed(0)) as i32;
        (cfg.tz, cfg.tz_offset_min) = (None, 12 * 60 - utc);
        cfg.sport = Sport { enabled: true, days: [true; 7], time_min: 11 * 60 + 50, until_min: 11 * 60 + 50, repeat: true, ..cfg.sport };
        crate::app::apply_config(&shared, cfg).unwrap();
        (shared, seen, dir)
    }

    fn line(id: &str, text: &str, ago_min: i64) -> Line {
        Line { id: id.into(), text: text.into(), at: clock::now_ts() - ago_min * MIN }
    }

    #[test]
    fn a_reminder_stands_until_the_iphone_is_at_the_gym() {
        let (shared, seen, dir) = app("card");
        let (cfg, tz) = settings(&shared);
        assert!(is_due(&rt(&shared).journal, &cfg, tz, clock::now_ts()));
        remind(&shared, &cfg, tz, clock::now_ts());
        assert_eq!(seen.lock().unwrap().card.as_ref().unwrap()["kind"], "gym");
        assert_eq!(seen.lock().unwrap().notices.len(), 1);
        assert!(!is_due(&rt(&shared).journal, &cfg, tz, clock::now_ts()));
        // The bare link says nothing, a mistyped word neither.
        take(&shared, &[line("a", "triggered", 0), line("b", "arive", 0)], clock::now_ts());
        assert!(seen.lock().unwrap().card.is_some());
        take(&shared, &[line("a", "triggered", 0), line("c", "arrive", 2)], clock::now_ts());
        assert!(seen.lock().unwrap().card.is_none());
        assert_eq!(sport_state(&shared).now.state, State::Gym);
        // Kept in the folder: the next start knows it.
        let j: Journal = store::read_json(&dir.join("sport.json")).unwrap();
        assert_eq!((j.visits.len(), j.signals.len()), (1, 3));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reminder_put_off_counts_from_the_press_and_its_card_goes_with_the_workouts_time() {
        let (shared, seen, dir) = app("later");
        let ((cfg, tz), now) = (settings(&shared), clock::now_ts());
        let again = |seen: &Mutex<Seen>| seen.lock().unwrap().card.as_ref().unwrap()["repeat_min"].as_u64();
        remind(&shared, &cfg, tz, now - 8 * MIN);
        assert_eq!(again(&seen), Some(10));
        sport_act(&shared, Act::Later);
        assert!(rt(&shared).journal.next_reminder(&cfg, tz, clock::now_ts()).unwrap() >= now + 10 * MIN);
        let ends = sport_state(&shared).now.ends;
        remind(&shared, &cfg, tz, ends - 5 * MIN);
        assert_eq!(again(&seen), None);
        close_card(&shared, &cfg, tz, ends - MIN);
        assert!(seen.lock().unwrap().card.is_some());
        close_card(&shared, &cfg, tz, ends);
        assert!(seen.lock().unwrap().card.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_repeat_nothing_promises_another_reminder() {
        let (shared, seen, dir) = app("once");
        let phone = || for_phone(&shared, clock::now_ts()).unwrap()["repeat_min"].as_u64();
        assert_eq!(phone(), Some(10));
        shared.lock().cfg.sport.repeat = false;
        let ((cfg, tz), now) = (settings(&shared), clock::now_ts());
        remind(&shared, &cfg, tz, now);
        assert!(seen.lock().unwrap().card.as_ref().unwrap()["repeat_min"].is_null() && phone().is_none());
        assert_eq!(rt(&shared).journal.next_reminder(&cfg, tz, now + 30 * MIN), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reminder_doesnt_cover_a_card_of_the_study_day() {
        let (shared, seen, dir) = app("cover");
        let (cfg, tz) = settings(&shared);
        shared.show_overlay(json!({ "kind": "block", "passive": false }));
        remind(&shared, &cfg, tz, clock::now_ts());
        assert_eq!(seen.lock().unwrap().card.as_ref().unwrap()["kind"], "block");
        assert_eq!(seen.lock().unwrap().notices.len(), 1);
        // Nor does what comes from the iPhone close it.
        take(&shared, &[line("a", "arrive", 0)], clock::now_ts());
        assert!(seen.lock().unwrap().card.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reminder_comes_after_a_card_of_the_study_day() {
        let (shared, seen, dir) = app("after");
        let (cfg, tz) = settings(&shared);
        let study = || shared.show_overlay(json!({ "kind": "await", "passive": false }));
        let remind = || remind(&shared, &cfg, tz, clock::now_ts());
        let card = || {
            card_again(&shared, &cfg, tz, clock::now_ts());
            seen.lock().unwrap().card.as_ref().map(|c| c["kind"].as_str().unwrap().to_owned())
        };
        let answer = || { shared.host.hide_overlay(); card() };
        // It took the reminder's place, or stood there first.
        (remind(), study());
        assert_eq!((card().as_deref(), answer().as_deref(), answer()), (Some("await"), Some("gym"), None));
        (study(), remind());
        assert_eq!((card().as_deref(), answer().as_deref(), answer()), (Some("await"), Some("gym"), None));
        // On the way by then.
        (study(), remind(), sport_act(&shared, Act::Going));
        assert_eq!((card().as_deref(), answer()), (Some("await"), None));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_web_apps_buttons_count_from_when_they_were_pressed() {
        let (shared, _, dir) = app("phone");
        let press = |msg: Value| from_phone(&shared, &msg);
        let now = clock::now_ts();
        press(json!({ "t": "sport", "act": "skip", "at": now }));
        assert_eq!(sport_state(&shared).now.state, State::Skipped);
        press(json!({ "t": "sport", "act": "undo", "at": now }));
        assert_eq!(sport_state(&shared).now.state, State::Late);
        press(json!({ "t": "sport", "act": "there", "at": now - 60 * MIN }));
        press(json!({ "t": "sport", "act": "done", "at": now - 5 * MIN }));
        press(json!({ "t": "sport", "from": now - 60 * MIN, "effort": 7, "at": now }));
        press(json!({ "t": "sport", "act": "no such button", "at": now }));
        let v = sport_state(&shared).now.visit.unwrap();
        assert_eq!((v.from, v.to, v.effort), (now - 60 * MIN, Some(now - 5 * MIN), Some(7)));
        // Off: neither the buttons nor the page.
        assert_eq!(for_phone(&shared, now).unwrap()["now"]["state"], "done");
        shared.lock().cfg.sport.enabled = false;
        press(json!({ "t": "sport", "act": "skip", "at": now }));
        assert!(rt(&shared).journal.skips.is_empty() && for_phone(&shared, now).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_skipped_day_stays_skipped_after_a_walk_past_the_gym() {
        let (shared, _, dir) = app("skip");
        sport_act(&shared, Act::Skip);
        take(&shared, &[line("a", "arrive", 1)], clock::now_ts());
        assert_eq!(sport_state(&shared).now.state, State::Gym);
        sport_act(&shared, Act::NotThere);
        assert_eq!(sport_state(&shared).now.state, State::Skipped);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_workout_logged_for_another_day_leaves_today_alone() {
        let (shared, _, dir) = app("logged");
        let (_, tz) = settings(&shared);
        let yesterday = clock::local_date(clock::now_ts(), tz).pred_opt();
        sport_log(&shared, "", 60, yesterday).unwrap();
        let v = sport_state(&shared);
        assert_eq!((v.now.state, clock::hm(v.journal.visits[0].from, tz)), (State::Late, "11:50".into()));
        sport_log(&shared, "", 60, None).unwrap();
        assert_eq!(sport_state(&shared).now.state, State::Done);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_link_stays_until_a_new_one_is_asked_for() {
        let (shared, _, dir) = app("link");
        let mut cfg = shared.lock().cfg.clone();
        let topic = cfg.sport.topic.clone();
        assert_eq!(topic.len(), 34);
        // A settings screen opened before the link was made must not drop it.
        cfg.sport.topic.clear();
        cfg.sport.minutes = 60;
        let saved = crate::app::apply_config(&shared, cfg).unwrap().sport;
        assert_eq!((saved.topic.as_str(), saved.minutes), (topic.as_str(), 60));
        sport_new_link(&shared);
        assert_ne!(shared.lock().cfg.sport.topic, topic);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn it_looks_often_only_when_that_helps() {
        let (shared, _, dir) = app("look");
        let (mut cfg, tz) = settings(&shared);
        let now = clock::now_ts();
        assert_eq!(rt(&shared).look_every(&cfg, tz, now), LOOK_SOON);
        cfg.days = [false; 7];
        assert_eq!(rt(&shared).look_every(&cfg, tz, now), LOOK);
        sport_setup(&shared);
        assert_eq!(rt(&shared).look_every(&cfg, tz, now), LOOK_SETUP);
        rt(&shared).fails = 40;
        assert_eq!(rt(&shared).look_every(&cfg, tz, now), LOOK_MAX);
        let _ = std::fs::remove_dir_all(dir);
    }
}
