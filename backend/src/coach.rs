//! The coach of Sport at work (`clockmanage_core::coach`): it has the AI of Settings → AI look for
//! races and at the training, gives it the tools for that and tells the user what came of it. The
//! pages of the saved races the app reads again itself, twice a day and before one is opened,
//! without any AI: a race that is sold out must not show. While the coach is off its thread doesn't
//! even start, or sleeps.

use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::Duration;

use clockmanage_core::ai;
use clockmanage_core::chrono::NaiveDate;
use clockmanage_core::clock::{self, Ts, TzSpec, MIN};
use clockmanage_core::coach::{self, Job, Notes, Word};
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::Failed;
use clockmanage_core::races::{self, Check, Distance, Draft, Race, Read};
use clockmanage_core::sport::Sport;
use clockmanage_core::tr;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ai::{agent, Task};
use crate::app::Shared;
use crate::{store, web};

/// How long after they were read the pages of the saved races are read again: by itself, when one
/// of them gave no answer, and when the user looks at the races.
const CHECK: i64 = 12 * 60 * MIN;
const CHECK_SILENT: i64 = 2 * 60 * MIN;
const CHECK_SEEN: i64 = 60 * MIN;
/// After a start or a sleep the network comes up first.
const SETTLE: i64 = MIN;
/// How many pages are read at once.
const AT_ONCE: usize = 6;
/// How long Apple keeps a push for an iPhone that is off, seconds.
const PUSH_TTL: u32 = 24 * 3600;

/// Who asked the coach to work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    Hand,
    Phone,
    Schedule,
}

/// What it does now.
struct Run {
    job: Job,
    /// The races it has found that weren't there.
    new: usize,
    /// It has read pages of races; it has saved what it was asked for.
    read: bool,
    saved: bool,
}

impl Run {
    fn new(job: Job) -> Self {
        Self { job, new: 0, read: false, saved: false }
    }
}

pub struct CoachRt {
    notes: Notes,
    run: Option<Run>,
    /// What the schedule's run came to waits for the end of a part of study: the new races.
    waiting: Option<usize>,
    /// When the pages of the races were last read again, whether one of them gave no answer, and
    /// whether they are being read now.
    checked: Ts,
    silent: bool,
    checking: bool,
    /// What the iPhone got last, and when.
    published: Option<(Value, Ts)>,
}

impl CoachRt {
    pub fn load(store: &store::Store) -> Self {
        let notes: Notes = store::read_json(&store.dir.join("coach.json")).unwrap_or_default();
        let checked = notes.races.iter().map(|r| r.checked).max().unwrap_or(0);
        Self { notes, run: None, waiting: None, checked, silent: false, checking: false, published: None }
    }

    /// The pages of the races were read at least `ago` ago, or at some time still to come: the clock
    /// was set back.
    fn unchecked_for(&self, ago: i64, now: Ts) -> bool {
        !self.notes.races.is_empty() && !self.checking && !(0..ago).contains(&(now - self.checked))
    }
}

/// What the Sport screen shows of the coach.
#[derive(Clone, Serialize)]
pub struct CoachView {
    pub word: Option<Word>,
    /// The races one can still enter.
    pub races: Vec<Race>,
    pub at_work: Option<Job>,
    /// The pages of the races are being read again.
    pub checking: bool,
    /// Why the last run came to nothing.
    pub failed: Option<Failed>,
    pub looked: Option<Ts>,
    /// The day it works next by itself.
    pub next: Option<NaiveDate>,
    /// Where the races are looked for; empty: nobody knows.
    pub near: String,
}

fn rt(shared: &Shared) -> std::sync::MutexGuard<'_, CoachRt> {
    shared.coach.lock().unwrap_or_else(|e| e.into_inner())
}

/// The settings and the time zone. Never asked for while `rt` is held, as in `crate::sport`.
fn settings(shared: &Shared) -> (Sport, TzSpec) {
    let g = shared.lock();
    (g.cfg.sport.clone(), g.cfg.tz_spec())
}

fn emit(shared: &Shared) {
    shared.host.event(crate::UiEvent::Sport);
}

/// Changes what the coach keeps, saves it and shows it.
fn change<T>(shared: &Shared, f: impl FnOnce(&mut Notes) -> Result<T, String>) -> Result<T, String> {
    let out = {
        let mut r = rt(shared);
        let out = f(&mut r.notes)?;
        let text = serde_json::to_string_pretty(&r.notes).map_err(|e| e.to_string())?;
        store::write_atomic(&shared.store.dir.join("coach.json"), &text).map_err(|e| e.to_string())?;
        out
    };
    emit(shared);
    Ok(out)
}

/// The thread, once the coach has been on since the app started.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Starts the thread the first time the coach is on, and wakes it after a change. A preview has none:
/// there nothing works by itself.
pub fn wake(shared: &Arc<Shared>) {
    if let Some(t) = THREAD.get() {
        t.unpark();
    } else if enabled(shared) && !shared.demo {
        THREAD.get_or_init(|| start(shared.clone()));
    }
}

/// Turned on or off in the settings. Where and how far to run is still to be set: by itself it
/// works for the first time the next day.
pub fn switched(shared: &Arc<Shared>) {
    let days = i64::from(settings(shared).0.coach.every_days) - 1;
    let _ = change(shared, |n| {
        (n.worked, n.failed) = (Some(clock::now_ts() - days * 24 * 60 * MIN), None);
        Ok(())
    });
    wake(shared);
}

pub fn enabled(shared: &Shared) -> bool {
    shared.lock().cfg.sport.coach_on()
}

fn check_on(shared: &Shared) -> Result<(), String> {
    if enabled(shared) { Ok(()) } else { Err(tr("coach_the_coach_is_off").to_string()) }
}

fn start(shared: Arc<Shared>) -> Thread {
    let handle = thread::Builder::new().name("coach".into()).spawn(move || {
        let (mut last, mut settled) = (0, 0);
        loop {
            if !enabled(&shared) {
                thread::park();
                continue;
            }
            thread::park_timeout(Duration::from_secs(5));
            let now = clock::now_ts();
            if now - last > SETTLE {
                settled = now + SETTLE;
            }
            last = now;
            let waiting = rt(&shared).waiting;
            if let Some(new) = waiting.filter(|_| !crate::meals::studying(&shared)) {
                tell(&shared, new, None);
            }
            if now < settled {
                continue;
            }
            let (cfg, tz) = settings(&shared);
            let (due, check) = {
                let r = rt(&shared);
                (r.run.is_none() && r.notes.due(&cfg.coach, tz, now), r.unchecked_for(if r.silent { CHECK_SILENT } else { CHECK }, now))
            };
            if check {
                check_all(&shared);
            }
            if due {
                let _ = work(&shared, By::Schedule, None);
            }
        }
    });
    handle.expect("coach thread").thread().clone()
}

// ---- the AI ----

fn task(job: Job) -> Task {
    let (tools, saves): (&'static [&'static str], _) = match job {
        Job::Races => (&["get_races", "find_races", "read_race_pages", "add_races"], "add_races"),
        Job::Word => (&["get_training", "set_coach_word"], "set_coach_word"),
    };
    Task {
        prompt: coach::prompt(job, clockmanage_core::i18n::get().key()),
        role: "You are the coach in the Sport section of ClockManage and work with its tools.",
        tools,
        saves,
        web: job == Job::Races,
        on: enabled,
    }
}

/// Has the coach work: look for races, look at the training, or both. It takes minutes: the end
/// comes as a notification.
pub fn work(shared: &Arc<Shared>, by: By, job: Option<Job>) -> Result<(), String> {
    check_on(shared)?;
    let jobs = job.map_or(vec![Job::Races, Job::Word], |job| vec![job]);
    {
        let mut r = rt(shared);
        if r.run.is_some() {
            return Err(tr("coach_the_coach_is_at_work_already").to_string());
        }
        (r.run, r.waiting) = (Some(Run::new(jobs[0])), None);
    }
    if by == By::Hand {
        // No key, no Claude Code: whoever has just pressed the button sees why.
        if let Err(e) = agent(shared, &task(jobs[0])) {
            rt(shared).run = None;
            return Err(e);
        }
    }
    let shared = shared.clone();
    thread::spawn(move || {
        let (mut new, mut looked, mut failed) = (0, false, None);
        for job in jobs {
            rt(&shared).run = Some(Run::new(job));
            emit(&shared);
            let task = task(job);
            let ended = agent(&shared, &task).and_then(|agent| agent.run(&shared, task));
            let run = rt(&shared).run.take();
            if !enabled(&shared) {
                // Turned off meanwhile: nothing more to say.
                return emit(&shared);
            }
            let Some(run) = run else { continue };
            new += run.new;
            // There may be no race one can still enter: then there is nothing to save.
            let done = run.saved || run.read && ended.is_ok();
            looked |= done && job == Job::Races;
            if !done && failed.is_none() {
                let (text, details) = match ended {
                    Err(e) => (e, String::new()),
                    Ok(out) => (ai::gave_up(&out).unwrap_or(tr("ai_the_agent_ended_without_a_result")).to_string(), out),
                };
                failed = Some(Failed { at: clock::now_ts(), text, details });
            }
        }
        let (now, tz) = (clock::now_ts(), settings(&shared).1);
        let _ = change(&shared, |n| {
            if by == By::Schedule || failed.is_some() {
                n.worked = Some(now);
            }
            n.failed = failed;
            if looked {
                n.looked = Some(now);
            }
            n.tidy(clock::local_date(now, tz));
            Ok(())
        });
        // What the schedule did waits while a part of study runs.
        if by == By::Schedule && crate::meals::studying(&shared) {
            rt(&shared).waiting = Some(new);
        } else {
            tell(&shared, new, job);
        }
    });
    Ok(())
}

/// Says on the PC and the iPhone what the last run came to.
fn tell(shared: &Shared, new: usize, job: Option<Job>) {
    let (title, text) = {
        let mut r = rt(shared);
        r.waiting = None;
        coach::news(&r.notes, new, job)
    };
    shared.notify(&title, &text);
    // The whole first: the push carries only the news.
    publish(shared, clock::now_ts());
    let push = json!({ "title": title, "body": text, "tag": "coach" }).to_string();
    if let Err(e) = crate::iphone::push(shared, &push, PUSH_TTL) {
        shared.notify(tr("meals_iphone"), &e);
    }
}

/// Notes what the agent of a run does; `false` when no run asked for it: an agent of the user's own
/// called the tool.
fn in_run(shared: &Shared, job: Job, f: impl FnOnce(&mut Run)) -> bool {
    rt(shared).run.as_mut().filter(|run| run.job == job).map(f).is_some()
}

// ---- its tools ----

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| tr!("coach_the_arguments_dont_fit", error = e))
}

/// Runs a tool of the coach, for its own agent or through MCP.
pub fn tool(shared: &Arc<Shared>, name: &str, args: Value) -> Result<Value, String> {
    let ((cfg, tz), now) = (settings(shared), clock::now_ts());
    match name {
        "get_training" => {
            let notes = rt(shared).notes.clone();
            Ok(coach::training(&crate::sport::journal(shared), &cfg, &notes, tz, now))
        }
        "set_coach_word" => {
            let word: Word = parse(args)?;
            let word = change(shared, |n| {
                let word = word.check(n, now)?;
                n.word = Some(word.clone());
                Ok(word)
            })?;
            if !in_run(shared, Job::Word, |run| run.saved = true) {
                shared.notice(&word.headline, &word.next);
            }
            Ok(json!({ "saved": true }))
        }
        "get_races" => Ok(coach::wishes(&rt(shared).notes, &cfg.coach, tz, now)),
        "find_races" => find(parse(args)?),
        "read_race_pages" => {
            #[derive(Deserialize)]
            struct Args {
                pages: Vec<String>,
            }
            let mut pages = parse::<Args>(args)?.pages;
            pages.truncate(6);
            in_run(shared, Job::Races, |run| run.read = true);
            Ok(json!({ "pages": each(pages, |url| for_agent(&url)) }))
        }
        _ => save(shared, args, &cfg, tz),
    }
}

/// Does `f` with every item, a few at once.
fn each<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let (mut items, f) = (items.into_iter().peekable(), &f);
    let mut out = vec![];
    while items.peek().is_some() {
        out.extend(thread::scope(|s| {
            let running: Vec<_> = items.by_ref().take(AT_ONCE).map(|item| s.spawn(move || f(item))).collect();
            running.into_iter().filter_map(|r| r.join().ok()).collect::<Vec<_>>()
        }));
    }
    out
}

#[derive(Deserialize)]
struct Wanted {
    distance: Distance,
    country: String,
    #[serde(default)]
    month: Option<String>,
    #[serde(default)]
    page: Option<u32>,
}

/// Races of the calendar.
fn find(w: Wanted) -> Result<Value, String> {
    let page = w.page.unwrap_or(1);
    let url = races::calendar_url(w.distance, &w.country, w.month.as_deref(), page).ok_or(tr("races_the_country_in_english"))?;
    let (_, html) = web::html(&url).map_err(|e| match e {
        Read::Silent(why) => tr!("races_the_calendar_doesnt_answer", error = why),
        _ => tr("races_the_calendar_has_no_such_page").to_string(),
    })?;
    let (mut races, left_out) = races::calendar(&html);
    races.retain(|r| w.month.as_ref().is_none_or(|month| r.date.starts_with(month.as_str())));
    Ok(json!({ "races": races, "left_out": left_out, "more": html.contains(&format!("?page={}\"", page + 1)) }))
}

/// A race's page in the calendar: the organiser's page it leads to, and whether it says sold out.
fn in_calendar(url: &str) -> Result<(Option<String>, bool), Read> {
    web::html(url).map(|(_, html)| races::calendar_race(&html))
}

/// What the agent gets of a page; with a race's page in the calendar also the organiser's.
fn for_agent(url: &str) -> Value {
    if url.starts_with(races::CALENDAR) {
        return match in_calendar(url) {
            Ok((_, true)) => json!({ "page": url, "sold_out_or_closed": true }),
            Ok((Some(official), _)) if !official.starts_with(races::CALENDAR) => json!({ "page": url, "organiser": for_agent(&official) }),
            Ok(_) => json!({ "page": url, "organiser": null }),
            Err(_) => json!({ "page": url, "error": tr("races_it_cant_be_read") }),
        };
    }
    let (at, read) = web::page(url, false);
    match (read.page(), &read) {
        (Some(page), _) => races::for_agent(&at, page),
        (None, Read::Silent(why)) => json!({ "page": url, "error": why }),
        _ => json!({ "page": url, "error": tr("races_it_cant_be_read") }),
    }
}

/// Saves the races one can enter; of the others it says why not.
fn save(shared: &Shared, args: Value, cfg: &Sport, tz: TzSpec) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Args {
        races: Vec<Value>,
    }
    let list = parse::<Args>(args)?.races;
    let checked = each(list, |race| {
        let name = race["name"].as_str().unwrap_or_default().to_string();
        (name, serde_json::from_value::<Draft>(race).map_err(|e| vec![e.to_string()]).and_then(|draft| check_draft(&draft, cfg, tz)))
    });
    let (mut found, mut refused) = (vec![], vec![]);
    for (name, race) in checked {
        match race {
            Ok(race) => found.push(race),
            Err(why) => refused.push(json!({ "name": name, "why": why })),
        }
    }
    let names: Vec<String> = found.iter().map(|r| r.name.clone()).collect();
    let now = clock::now_ts();
    let (new, all) = change(shared, |n| {
        let new = found.into_iter().map(|race| races::add(&mut n.races, race)).filter(|new| *new).count();
        n.looked = Some(now);
        Ok((new, n.shown(&cfg.coach, tz, now).len()))
    })?;
    if !in_run(shared, Job::Races, |run| (run.new, run.saved) = (run.new + new, true)) && new > 0 {
        shared.notice(tr("coach_races"), &tr!("coach_new_races", n = new));
    }
    Ok(json!({ "saved": names, "refused": refused, "races_in_the_app": all }))
}

fn check_draft(draft: &Draft, cfg: &Sport, tz: TzSpec) -> Result<Race, Vec<String>> {
    if draft.calendar.as_ref().is_some_and(|url| url.starts_with(races::CALENDAR) && matches!(in_calendar(url), Ok((_, true)))) {
        return Err(vec![tr("races_the_calendar_says_its_closed").into()]);
    }
    let pages = draft.pages().into_iter().map(|url| { let read = web::page(&url, false).1; (url, read) }).collect();
    let now = clock::now_ts();
    draft.check(&pages, &cfg.coach.distances, &cfg.coach.near(tz), now, clock::local_date(now, tz))
}

// ---- the same pages again ----

/// Reads the pages of the races again: what is sold out by now goes at once.
fn check_all(shared: &Shared) {
    if std::mem::replace(&mut rt(shared).checking, true) {
        return;
    }
    emit(shared);
    let found = check_races(shared, None);
    {
        let mut r = rt(shared);
        (r.checking, r.checked, r.silent) = (false, clock::now_ts(), found.contains(&Check::Unknown));
    }
    emit(shared);
}

/// Reads the pages of the races again, or of the `only` one, and says what came of each.
fn check_races(shared: &Shared, only: Option<&str>) -> Vec<Check> {
    let (cfg, tz) = settings(shared);
    let (near, today) = (cfg.coach.near(tz), clock::local_date(clock::now_ts(), tz));
    let list: Vec<Race> = rt(shared).notes.races.iter().filter(|r| r.near == near && r.date > today && only.is_none_or(|page| r.page == page)).cloned().collect();
    let read = each(list, |mut race| {
        let pages = race.pages.keys().map(|url| (url.clone(), web::page(url, true).1)).collect();
        let mut found = race.check(&pages, clock::now_ts());
        // The calendar may learn of the last place first.
        if found == Check::Open && race.calendar.as_ref().is_some_and(|url| matches!(in_calendar(url), Ok((_, true)))) {
            (found, race.checked) = (Check::Closed, 0);
        }
        (race, found)
    });
    let found = read.iter().map(|(_, found)| *found).collect();
    if !read.is_empty() {
        let _ = change(shared, |n| {
            for (race, _) in read {
                // Unless the agent has saved it anew meanwhile.
                if let Some(saved) = n.races.iter_mut().find(|r| r.page == race.page && r.date == race.date && r.pages == race.pages) {
                    (saved.open, saved.checked) = (race.open, race.checked);
                }
            }
            Ok(())
        });
    }
    found
}

// ---- the iPhone ----

/// Sends the coach's word and the races to the web app when they changed, and every 10 hours (ntfy
/// keeps messages 12 h). Called by the iPhone thread, and before a push.
pub fn publish(shared: &Shared, now: Ts) {
    let (cfg, tz) = settings(shared);
    if !cfg.coach_on() {
        return;
    }
    let msg = {
        let r = rt(shared);
        let msg = coach::for_phone(&r.notes, &cfg.coach, tz, now, r.run.as_ref().map(|run| run.job));
        if r.published.as_ref().is_some_and(|(sent, at)| *sent == msg && now - at < 10 * 60 * MIN) {
            return;
        }
        msg
    };
    let mut dated = msg.clone();
    dated["at"] = json!(now);
    if crate::iphone::send(shared, &dated) == Ok(true) {
        rt(shared).published = Some((msg, now));
    }
}

/// A new iPhone: it gets everything again.
pub fn forget_published(shared: &Shared) {
    rt(shared).published = None;
}

/// What the web app asks of the coach. It waits ten minutes: asked while the PC was off, nothing is
/// done hours later.
pub fn from_phone(shared: &Arc<Shared>, msg: &Value) {
    let asked = serde_json::from_value::<Job>(msg["ask"].clone());
    if let (Ok(job), true) = (asked, clock::now_ts() - msg["at"].as_i64().unwrap_or(0) <= 10 * MIN) {
        let _ = work(shared, By::Phone, Some(job));
    }
}

// ---- what the windows ask for ----

pub fn coach_state(s: &Shared) -> CoachView {
    let ((cfg, tz), now) = (settings(s), clock::now_ts());
    let r = rt(s);
    CoachView {
        word: r.notes.word.clone(),
        races: r.notes.shown(&cfg.coach, tz, now).into_iter().cloned().collect(),
        at_work: r.run.as_ref().map(|run| run.job),
        checking: r.checking,
        failed: r.notes.failed.clone(),
        looked: r.notes.looked,
        next: r.notes.next(&cfg.coach, tz),
        near: cfg.coach.near(tz),
    }
}

/// "Find races" or "Ask the coach".
pub fn coach_work(s: &Arc<Shared>, job: Job) -> Result<(), String> {
    work(s, By::Hand, Some(job))
}

/// The races are on the screen: unless that was done lately, reads their pages again.
pub fn coach_seen(s: &Arc<Shared>) {
    if enabled(s) && !s.demo && rt(s).unchecked_for(CHECK_SEEN, clock::now_ts()) {
        let s = s.clone();
        thread::spawn(move || check_all(&s));
    }
}

/// Opens the organiser's page of a race, unless the entries have closed since the last look.
/// Reads its pages first: never on a UI thread.
pub fn coach_open(s: &Shared, page: &str) -> Result<(), String> {
    check_on(s)?;
    if check_races(s, Some(page)).first().is_none_or(|found| *found == Check::Closed) {
        return Err(tr("races_its_entries_have_closed").into());
    }
    let url = web::address(page).ok_or(tr("races_only_public_https_pages"))?;
    crate::system::open_page(url.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sport::tests::app;
    use clockmanage_core::chrono::{self, Datelike};
    use clockmanage_core::page::Page;

    fn on(name: &str) -> (Arc<Shared>, std::sync::Arc<std::sync::Mutex<crate::sport::tests::Seen>>, std::path::PathBuf) {
        let (shared, seen, dir) = app(name);
        shared.lock().cfg.sport.coach.enabled = true;
        (shared, seen, dir)
    }

    fn put(url: &str, text: &str) {
        let text = format!("{text}\nTrať vede po rovné cyklostezce podél řeky a zpět na náměstí. Zázemí, šatny, sprchy a úschovna jsou ve sportovní hale hned vedle startu, parkování je zdarma na louce za stadionem.");
        web::tests::SITES.lock().unwrap().insert(url.into(), Read::Page(Page { text, ..Page::default() }));
    }

    #[test]
    fn a_race_shows_only_as_long_as_one_can_enter_it() {
        let (shared, seen, dir) = on("races");
        let url = "https://coach-test.cz/beh";
        let date = chrono::Utc::now().date_naive() + chrono::Duration::days(90);
        let page = |more: &str| put(url, &format!("{}. {}. {}\nPůlmaraton: registrace je otevřena\n{more}", date.day(), date.month(), date.year()));
        page("");
        let race = |quote: &str| json!({ "name": "Běh kolem řeky", "date": date, "place": "Nymburk", "page": url, "entry_page": url, "open": [{ "distance": "half", "quote": quote }] });
        // One with a made-up quote, one that isn't a race at all, and a real one.
        let said = tool(&shared, "add_races", json!({ "races": [race("Registrace na maraton běží"), { "name": "x" }, race("Půlmaraton: registrace je otevřena")] })).unwrap();
        assert_eq!((&said["saved"], said["refused"].as_array().unwrap().len(), &said["races_in_the_app"]), (&json!(["Běh kolem řeky"]), 2, &json!(1)), "{said}");
        assert_eq!(seen.lock().unwrap().notices.len(), 1, "nobody asked for it here: the app says so");
        let races = || coach_state(&shared).races.len();
        check_all(&shared);
        assert_eq!(races(), 1);
        // The site is down: nobody knows.
        web::tests::SITES.lock().unwrap().insert(url.into(), Read::Silent("timeout".into()));
        check_all(&shared);
        assert!(races() == 1 && rt(&shared).silent);
        page("Půlmaraton: VYPRODÁNO");
        check_all(&shared);
        assert_eq!(races(), 0);
        assert!(coach_open(&shared, url).is_err());
        // It is so on the disk too, and comes back with the places.
        assert_eq!(CoachRt::load(&shared.store).notes.races[0].checked, 0);
        page("");
        check_all(&shared);
        assert_eq!(races(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_coach_speaks_and_is_asked_only_while_it_is_on() {
        let (shared, seen, dir) = on("word");
        let word = json!({ "mood": "happy", "headline": "Хорошая неделя", "text": "Две тренировки из двух.", "next": "В среду — зал." });
        tool(&shared, "set_coach_word", word.clone()).unwrap();
        assert_eq!(seen.lock().unwrap().notices, ["Хорошая неделя"]);
        assert_eq!(coach_state(&shared).word.unwrap().next, "В среду — зал.");
        assert!(tool(&shared, "set_coach_word", json!({ "mood": "angry" })).is_err());
        // In a run of its own the end of the run is the news.
        rt(&shared).run = Some(Run::new(Job::Word));
        tool(&shared, "set_coach_word", word).unwrap();
        assert!(rt(&shared).run.as_ref().unwrap().saved && seen.lock().unwrap().notices.len() == 1);
        assert_eq!(work(&shared, By::Hand, None).unwrap_err(), tr("coach_the_coach_is_at_work_already"));
        rt(&shared).run = None;
        assert!(tool(&shared, "get_training", json!({})).unwrap()["weeks"].is_array());
        shared.lock().cfg.sport.enabled = false;
        assert!(work(&shared, By::Hand, None).is_err() && coach_open(&shared, "https://coach-test.cz").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_schedule_starts_the_day_after_it_is_turned_on() {
        let (shared, _, dir) = on("schedule");
        let (cfg, tz) = settings(&shared);
        assert!(rt(&shared).notes.due(&cfg.coach, tz, clock::now_ts()), "never worked; it is noon here");
        switched(&shared);
        assert!(!rt(&shared).notes.due(&cfg.coach, tz, clock::now_ts()));
        assert_eq!(coach_state(&shared).next, clock::local_date(clock::now_ts(), tz).succ_opt());
        assert!(!rt(&shared).unchecked_for(CHECK, clock::now_ts()), "no races, nothing to read");
        let _ = std::fs::remove_dir_all(dir);
    }
}
